impl<'a> Codegen<'a> {
    fn call_std_data(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("`std.data.{name}` argument {index}"), span)),
            }
        };
        let parse_error = |this: &Self| -> Cg<CType> {
            this.main_enums
                .get("ParseError")
                .copied()
                .map(|i| this.enum_ctype(i))
                .ok_or_else(|| this.unsupported("the `ParseError` type", span))
        };
        match name {
            "parseCsv" | "parseCsvWith" => {
                let text = text_arg(self, 0)?;
                let delim = if name == "parseCsvWith" {
                    Some(text_arg(self, 1)?)
                } else {
                    None
                };
                let inner = self.intern_list(CType::TextList);
                let pe = parse_error(self)?;
                let id = self.result_type(inner, pe);
                let (_, prefix, list_c, _) = self.list_info(inner).unwrap();
                let err = self.ext_error_value(
                    "ParseError",
                    "Invalid",
                    "m_text(m_rt_json_last_error())",
                );
                let call = if name == "parseCsv" {
                    "m_rt_parse_csv(text, &ok)".to_string()
                } else {
                    "m_rt_parse_csv_with(text, delimiter, &ok)".to_string()
                };
                let body = format!("    bool ok = true;\n    MJsonList rows = {call};\n    if (!ok) return m_res_{id}_err({err});\n    {list_c} out = {prefix}_empty();\n    for (size_t r = 0; r < rows.len; r++) {{\n        MJsonList *row = m_rt_json_get_array_value(rows.items[r]);\n        MStrList inner = m_ltext_empty();\n        if (row) for (size_t c = 0; c < row->len; c++) {{ MStr *s = NULL; m_rt_json_get_text_value(row->items[c], &s); m_ltext_push(&inner, s ? s : m_text(\"\")); }}\n        {prefix}_push(&out, inner);\n    }}\n    return m_res_{id}_ok(out);");
                let params = if delim.is_some() {
                    "MStr *text, MStr *delimiter"
                } else {
                    "MStr *text"
                };
                let helper = self.add_res_helper(id, params, &body);
                Ok(Some(if let Some(d) = delim {
                    format!("{helper}({text}, {d})")
                } else {
                    format!("{helper}({text})")
                }))
            }
            "parseToml" | "parseXml" => {
                let text = text_arg(self, 0)?;
                let pe = parse_error(self)?;
                let id = self.result_type(CType::Json, pe);
                let func = if name == "parseToml" {
                    "m_rt_json_parse_toml"
                } else {
                    "m_rt_parse_xml"
                };
                let err = self.ext_error_value(
                    "ParseError",
                    "Invalid",
                    "m_text(m_rt_json_last_error())",
                );
                let helper = self.add_res_helper(id, "MStr *text", &format!("    bool ok = true; MJson *value = {func}(text, &ok);\n    if (ok && value) return m_res_{id}_ok(value);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({text})")))
            }
            "parseJsonLines" => {
                let text = text_arg(self, 0)?;
                let inner = self.intern_list(CType::Json);
                let Some(je) = self.main_enums.get("JsonError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(inner, self.enum_ctype(je));
                let (_, prefix, list_c, _) = self.list_info(inner).unwrap();
                let err = self.ext_error_value(
                    "JsonError",
                    "InvalidSyntax",
                    "m_text(m_rt_json_last_error())",
                );
                let helper = self.add_res_helper(id, "MStr *text", &format!("    bool ok = true; MJsonList parsed = m_rt_parse_json_lines(text, &ok);\n    if (!ok) return m_res_{id}_err({err});\n    {list_c} out = {prefix}_empty();\n    for (size_t i = 0; i < parsed.len; i++) {prefix}_push(&out, parsed.items[i]);\n    return m_res_{id}_ok(out);"));
                Ok(Some(format!("{helper}({text})")))
            }
            "formatCsv" | "formatCsvWith" => {
                let rows_arg = args
                    .get(0)
                    .ok_or_else(|| self.unsupported("`std.data.formatCsv` argument", span))?;
                let rows_ty = self
                    .expr_type_robust(&rows_arg.value)
                    .or_else(|| self.ty(&rows_arg.value).ok())
                    .ok_or_else(|| self.unsupported("`std.data.formatCsv` rows type", span))?;
                let (elem, _, outer_c, _) = self
                    .list_info(rows_ty)
                    .ok_or_else(|| self.unsupported("`std.data.formatCsv` rows list", span))?;
                if self.list_info(elem).is_none() {
                    return Err(self.unsupported("`std.data.formatCsv` row list", span));
                }
                let rows = self.expr(&rows_arg.value)?;
                let delim = if name == "formatCsvWith" {
                    Some(text_arg(self, 1)?)
                } else {
                    None
                };
                let func = if delim.is_some() {
                    "m_rt_format_csv_rows_with"
                } else {
                    "m_rt_format_csv_rows"
                };
                let params = if delim.is_some() {
                    format!("{outer_c} rows, MStr *delimiter")
                } else {
                    format!("{outer_c} rows")
                };
                let call = if delim.is_some() {
                    "m_rt_format_csv_rows_with(rows.len, native_rows, delimiter)".to_string()
                } else {
                    "m_rt_format_csv_rows(rows.len, native_rows)".to_string()
                };
                let helper = self.add_helper(format!("static MStr *@H@({params}) {{\n    MStrList *native_rows = (MStrList *)calloc(rows.len ? rows.len : 1, sizeof(MStrList));\n    for (size_t i = 0; i < rows.len; i++) native_rows[i] = rows.items[i];\n    MStr *out = {call};\n    free(native_rows);\n    return out;\n}}\n"));
                Ok(Some(if let Some(d) = delim {
                    format!("{helper}({rows}, {d})")
                } else {
                    format!("{helper}({rows})")
                }))
            }
            "formatToml" | "formatXml" => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Json)?,
                    None => return Err(self.unsupported(&format!("`std.data.{name}` argument"), span)),
                };
                let pe = parse_error(self)?;
                let id = self.result_type(CType::Text, pe);
                let func = if name == "formatToml" {
                    "m_rt_format_toml"
                } else {
                    "m_rt_format_xml"
                };
                let err = self.ext_error_value(
                    "ParseError",
                    "Invalid",
                    "m_text(m_rt_json_last_error())",
                );
                let helper = self.add_res_helper(id, "MJson *value", &format!("    bool ok = true; MStr *out = {func}(value, &ok);\n    if (ok && out) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({value})")))
            }
            "xmlEscape" | "xmlUnescape" => {
                let text = text_arg(self, 0)?;
                let func = if name == "xmlEscape" {
                    "m_rt_xml_escape"
                } else {
                    "m_rt_xml_unescape"
                };
                Ok(Some(format!("{func}({text})")))
            }
            "writeCsvRow" => {
                let fields = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::TextList)?,
                    None => return Err(self.unsupported("`std.data.writeCsvRow` argument", span)),
                };
                Ok(Some(format!("m_rt_write_csv_row({fields})")))
            }
            "escapeCsv" => Ok(None),
            _ => Ok(None),
        }
    }
}
