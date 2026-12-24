impl<'a> Codegen<'a> {
    fn cli_method_call(&mut self, receiver: &Expr, receiver_ty: CType, name: &str, args: &[Arg], span: Span) -> Cg<String> {
        let recv = self.expr(receiver)?;
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("`ArgParser.{name}` argument {index}"), span)),
            }
        };
        match receiver_ty {
            CType::ArgParser => match name {
                "flag" | "option" => {
                    let long = text_arg(self, 0)?;
                    let short = text_arg(self, 1)?;
                    let help = text_arg(self, 2)?;
                    let func = if name == "flag" { "m_rt_cli_parser_flag" } else { "m_rt_cli_parser_option" };
                    Ok(format!("({func}({recv}, {long}, {short}, {help}), 0)"))
                }
                "positional" => {
                    let pname = text_arg(self, 0)?;
                    let help = text_arg(self, 1)?;
                    let required = match args.get(2) {
                        Some(arg) => self.coerce_expr(&arg.value, CType::Bool)?,
                        None => return Err(self.unsupported("`ArgParser.positional` argument", span)),
                    };
                    Ok(format!("(m_rt_cli_parser_positional({recv}, {pname}, {help}, {required}), 0)"))
                }
                "command" => {
                    let cname = text_arg(self, 0)?;
                    let description = text_arg(self, 1)?;
                    let sub = self.coerce_expr(&args[2].value, CType::ArgParser)?;
                    Ok(format!("(m_rt_cli_parser_command({recv}, {cname}, {description}, {sub}), 0)"))
                }
                "help" | "format" => Ok(format!("m_rt_cli_parser_help({recv})")),
                "parse" => {
                    let values = match args.get(0) {
                        Some(arg) => self.coerce_expr(&arg.value, CType::TextList)?,
                        None => return Err(self.unsupported("`ArgParser.parse` argument", span)),
                    };
                    let Some(pe) = self.main_enums.get("ParseError").copied() else {
                        return Err(self.unsupported("the `ParseError` type", span));
                    };
                    let id = self.result_type(CType::ParsedArgs, self.enum_ctype(pe));
                    let err = self.ext_error_value("ParseError", "Invalid", "error ? error : m_text(\"invalid arguments\")");
                    let helper = self.add_res_helper(id, "MRtCliParser *parser, MStrList args", &format!("    MRtCliParsed *out = NULL; MStr *error = NULL;\n    if (m_rt_cli_parser_parse(parser, args, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                    Ok(format!("{helper}({recv}, {values})"))
                }
                _ => Err(self.unsupported(&format!("the ArgParser method `{name}`"), span)),
            },
            CType::ParsedArgs => match name {
                "flag" => {
                    let key = text_arg(self, 0)?;
                    Ok(format!("m_rt_cli_parsed_flag({recv}, {key})"))
                }
                "option" => {
                    let key = text_arg(self, 0)?;
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MRtCliParsed *parsed, MStr *key) {{\n    MStr *out = NULL;\n    if (m_rt_cli_parsed_option(parsed, key, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv}, {key})"))
                }
                "optionOr" => {
                    let key = text_arg(self, 0)?;
                    let fallback = text_arg(self, 1)?;
                    Ok(format!("m_rt_cli_parsed_option_or({recv}, {key}, {fallback})"))
                }
                "optionAll" => {
                    let key = text_arg(self, 0)?;
                    Ok(format!("m_rt_cli_parsed_option_all({recv}, {key})"))
                }
                "positional" => {
                    let index = match args.get(0) {
                        Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                        None => return Err(self.unsupported("`ParsedArgs.positional` argument", span)),
                    };
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MRtCliParsed *parsed, int64_t index) {{\n    MStr *out = NULL;\n    if (m_rt_cli_parsed_positional(parsed, index, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv}, {index})"))
                }
                "positionals" => Ok(format!("m_rt_cli_parsed_positionals({recv})")),
                "command" => {
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MRtCliParsed *parsed) {{\n    MStr *out = NULL;\n    if (m_rt_cli_parsed_command(parsed, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv})"))
                }
                "commandArgs" => {
                    let opt = self.option_type(CType::ParsedArgs);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MRtCliParsed *parsed) {{\n    MRtCliParsed *out = m_rt_cli_parsed_command_args(parsed);\n    if (out) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(format!("{helper}({recv})"))
                }
                "help" => Ok(format!("m_rt_cli_parsed_help({recv})")),
                "format" => Ok(format!("m_rt_cli_parsed_format({recv})")),
                _ => Err(self.unsupported(&format!("the ParsedArgs method `{name}`"), span)),
            },
            _ => Err(self.unsupported("this command-line method", span)),
        }
    }

    fn call_std_cli(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("`std.cli.{name}` argument {index}"), span)),
            }
        };
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(&format!("`std.cli.{name}` argument {index}"), span)),
            }
        };
        match name {
            "bold" | "dim" | "italic" | "underline" | "red" | "green" | "yellow" | "blue"
            | "magenta" | "cyan" | "white" | "gray" => {
                let text = text_arg(self, 0)?;
                let code = match name {
                    "bold" => "1", "dim" => "2", "italic" => "3", "underline" => "4",
                    "red" => "31", "green" => "32", "yellow" => "33", "blue" => "34",
                    "magenta" => "35", "cyan" => "36", "white" => "37", _ => "90",
                };
                Ok(Some(format!("m_rt_cli_style({text}, \"{code}\")")))
            }
            "clearLine" => Ok(Some("m_rt_cli_clear_line()".into())),
            "clearScreen" => Ok(Some("m_rt_cli_clear_screen()".into())),
            "cursorUp" | "cursorDown" | "cursorToColumn" => {
                let value = int_arg(self, 0)?;
                let expr = match name {
                    "cursorUp" => format!("m_rt_cli_cursor({value}, 'A')"),
                    "cursorDown" => format!("m_rt_cli_cursor({value}, 'B')"),
                    _ => format!("m_rt_cli_cursor_to_column({value})"),
                };
                Ok(Some(expr))
            }
            "progressBar" => {
                let label = text_arg(self, 0)?;
                let done = int_arg(self, 1)?;
                let total = int_arg(self, 2)?;
                let width = int_arg(self, 3)?;
                Ok(Some(format!("m_rt_cli_progress_bar({label}, {done}, {total}, {width})")))
            }
            "spinner" => {
                let frame = int_arg(self, 0)?;
                let label = text_arg(self, 1)?;
                Ok(Some(format!("m_rt_cli_spinner({frame}, {label})")))
            }
            "colorEnabled" => Ok(Some("true".into())),
            "table" => {
                let headers = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::TextList)?,
                    None => return Err(self.unsupported("`std.cli.table` headers", span)),
                };
                let rows_arg = args
                    .get(1)
                    .ok_or_else(|| self.unsupported("`std.cli.table` rows", span))?;
                let rows_ty = self
                    .expr_type_robust(&rows_arg.value)
                    .or_else(|| self.ty(&rows_arg.value).ok())
                    .ok_or_else(|| self.unsupported("`std.cli.table` rows type", span))?;
                let (_, _, outer_c, _) = self
                    .list_info(rows_ty)
                    .ok_or_else(|| self.unsupported("`std.cli.table` rows type", span))?;
                let rows = self.expr(&rows_arg.value)?;
                let helper = self.add_helper(format!("static MStr *@H@(MStrList headers, {outer_c} rows) {{\n    MRtCliTable *table = m_rt_cli_table_new(headers);\n    for (size_t i = 0; i < rows.len; i++) m_rt_cli_table_row_push(table, rows.items[i]);\n    return m_rt_cli_table_finish(table);\n}}\n"));
                Ok(Some(format!("{helper}({headers}, {rows})")))
            }
            _ => Ok(None),
        }
    }
}
