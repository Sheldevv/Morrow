impl<'a> Codegen<'a> {
    fn closure_call_expr(closure: &str, params: &str, ret: &str, args: &str) -> String {
        let ptr_params = if params.is_empty() {
            "void *".to_string()
        } else {
            format!("void *, {params}")
        };
        if ret == "void" {
            format!("((void (*)({ptr_params}))(({closure}).invoke))(({closure}).env{}{})", if args.is_empty() { "" } else { ", " }, args)
        } else {
            format!("(({ret} (*)({ptr_params}))(({closure}).invoke))(({closure}).env{}{})", if args.is_empty() { "" } else { ", " }, args)
        }
    }

    fn call_std_concurrent(
        &mut self,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(&format!("`std.concurrent.{name}` argument {index}"), span)),
            }
        };
        match name {
            "atomic" => {
                let value = int_arg(self, 0)?;
                Ok(Some(format!("m_rt_ext_atomic_new({value})")))
            }
            "workerCount" => Ok(Some("m_rt_ext_worker_count()".into())),
            "yield" => Ok(Some("0".into())),
            "taskQueue" => Ok(Some("m_rt_ext_task_queue_new()".into())),
            "channel" => Ok(Some("m_rt_ext_channel_i64_new()".into())),
            "mutex" => {
                let initial = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => "0".to_string(),
                };
                Ok(Some(format!("m_rt_ext_mutex_i64_new({initial})")))
            }
            "parallelMap" => {
                let list_arg = args
                    .get(0)
                    .ok_or_else(|| self.unsupported("`std.concurrent.parallelMap` list", span))?;
                let list_ty = self
                    .expr_type_robust(&list_arg.value)
                    .or_else(|| self.ty(&list_arg.value).ok())
                    .ok_or_else(|| self.unsupported("`std.concurrent.parallelMap` list type", span))?;
                let (elem, _, _, _) = self
                    .list_info(list_ty)
                    .ok_or_else(|| self.unsupported("`std.concurrent.parallelMap` list type", span))?;
                let CType::Function(fid) = self.ty(&args[1].value)? else {
                    return Err(self.unsupported("`std.concurrent.parallelMap` callback", span));
                };
                let ret = self.fn_type(fid).ret;
                let recv = self.expr(&list_arg.value)?;
                let closure = self.closure_arg(&args[1], span)?;
                if elem == CType::Int && ret == CType::Int && matches!(list_ty, CType::IntList) {
                    return Ok(Some(format!("m_rt_ext_parallel_map_i64({recv}, {closure})")));
                }
                let out_ty = self.intern_list(ret);
                let (_, out_prefix, out_c, _) = self.list_info(out_ty).unwrap();
                let elem_c = self.c_type_name(elem);
                let ret_c = self.c_type_name(ret);
                let call = Self::closure_call_expr("function", &elem_c, &ret_c, "input.items[i]");
                let in_c = self.c_type_name(list_ty);
                let helper = self.add_helper(format!("static {out_c} @H@({in_c} input, MClosure function) {{\n    {out_c} out = {out_prefix}_empty();\n    for (size_t i = 0; i < input.len; i++) {{ {ret_c} mapped = {call}; {out_prefix}_push(&out, mapped); }}\n    return out;\n}}\n"));
                Ok(Some(format!("{helper}({recv}, {closure})")))
            }
            "parallelFor" => {
                let start = int_arg(self, 0)?;
                let end = int_arg(self, 1)?;
                let closure = self.closure_arg(&args[2], span)?;
                let call = Self::closure_call_expr("function", "int64_t", "void", "i");
                let helper = self.add_helper(format!("static void @H@(int64_t start, int64_t end, MClosure function) {{\n    for (int64_t i = start; i < end; i++) {call};\n}}\n"));
                Ok(Some(format!("({helper}({start}, {end}, {closure}), 0)")))
            }
            _ => Ok(None),
        }
    }

    fn call_std_reflect(
        &mut self,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        let value_arg = match args.get(0) {
            Some(arg) => arg,
            None => return Err(self.unsupported(&format!("`std.reflect.{name}` argument"), span)),
        };
        let ty = self
            .expr_type_robust(&value_arg.value)
            .or_else(|| self.ty(&value_arg.value).ok())
            .unwrap_or(CType::Int);
        match name {
            "typeName" | "valueKind" => {
                let label = if name == "valueKind" {
                    match ty {
                        CType::Int => "int".into(),
                        CType::Float => "float".into(),
                        CType::Bool => "bool".into(),
                        CType::Text => "text".into(),
                        CType::Struct(_) => "struct".into(),
                        CType::Json => "json".into(),
                        CType::Option(_) => "option".into(),
                        CType::Result(_) => "result".into(),
                        CType::TextList | CType::IntList | CType::List(_) | CType::StructList(_) => "list".into(),
                        _ => "unknown".into(),
                    }
                } else {
                    self.type_label(ty)
                };
                Ok(Some(format!("m_text({})", c_string_literal(&label))))
            }
            "fields" | "methodNames" => {
                if name == "fields" {
                    if let CType::Struct(index) = ty {
                        let items = self.structs[index]
                            .fields
                            .iter()
                            .map(|(n, _)| format!("m_text({})", c_string_literal(n)))
                            .collect::<Vec<_>>();
                        let code = if items.is_empty() {
                            "m_text_list(0, NULL)".to_string()
                        } else {
                            format!("m_text_list({}, (MStr *[]){{{}}})", items.len(), items.join(", "))
                        };
                        return Ok(Some(code));
                    }
                }
                Ok(Some("m_text_list(0, NULL)".into()))
            }
            "fieldCount" => {
                let count = if let CType::Struct(index) = ty {
                    self.structs[index].fields.len()
                } else {
                    0
                };
                Ok(Some(format!("INT64_C({count})")))
            }
            "isStruct" => Ok(Some(if matches!(ty, CType::Struct(_)) { "true".into() } else { "false".into() })),
            "isEnum" => Ok(Some(if matches!(ty, CType::Enum(_) | CType::PayloadEnum(_)) { "true".into() } else { "false".into() })),
            "hasMethod" => Ok(Some("false".into())),
            "enumVariant" => {
                let opt = self.option_type(CType::Text);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(void) {{ return m_opt_{opt}_none(); }}\n"));
                Ok(Some(format!("{helper}()")))
            }
            "getField" | "hasField" => {
                let key = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported(&format!("`std.reflect.{name}` key"), span)),
                };
                let opt = self.option_type(CType::Json);
                if let CType::Struct(index) = ty {
                    let fields = self.structs[index].fields.clone();
                    let value = self.expr(&value_arg.value)?;
                    let mut arms = String::new();
                    for (fname, fty) in &fields {
                        let encoder = self.json_encode_helper(*fty)?;
                        arms.push_str(&format!("    if (m_text_eq(key, m_text({}))) return m_opt_{opt}_some({encoder}(value.{}));\n", c_string_literal(fname), c_field_name(fname)));
                    }
                    let helper = self.add_helper(format!("static mopt_{opt} @H@({} value, MStr *key) {{\n{arms}    return m_opt_{opt}_none();\n}}\n", self.c_type_name(ty)));
                    if name == "hasField" {
                        Ok(Some(format!("({helper}({value}, {key}).present)")))
                    } else {
                        Ok(Some(format!("{helper}({value}, {key})")))
                    }
                } else if name == "hasField" {
                    Ok(Some("false".into()))
                } else {
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(void) {{ return m_opt_{opt}_none(); }}\n"));
                    Ok(Some(format!("({helper}(), (void)0, {helper}())")))
                }
            }
            "valueToJson" => {
                let value = self.expr(&value_arg.value)?;
                let encoder = self.json_encode_helper(ty)?;
                let Some(je) = self.main_enums.get("JsonError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::Json, self.enum_ctype(je));
                let helper = self.add_res_helper(id, &format!("{} value", self.c_type_name(ty)), &format!("    (void)value;\n    MJson *encoded = {encoder}(value);\n    if (encoded) return m_res_{id}_ok(encoded);\n    return m_res_{id}_err({});", self.ext_error_value("JsonError", "InvalidSyntax", "m_text(\"cannot encode value\")")));
                Ok(Some(format!("{helper}({value})")))
            }
            _ => Ok(None),
        }
    }

    fn call_std_debug(
        &mut self,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        match name {
            "assert" => {
                let cond = match args.get(0) {
                    Some(arg) => self.expr(&arg.value)?,
                    None => return Err(self.unsupported("`std.debug.assert` condition", span)),
                };
                let msg = match args.get(1) {
                    Some(arg) => self.as_text(&arg.value)?,
                    None => "m_text(\"assertion failed\")".into(),
                };
                Ok(Some(format!("m_assert({cond}, {msg})")))
            }
            "assertEq" | "assertNotEqual" => {
                let first = args
                    .get(0)
                    .ok_or_else(|| self.unsupported(&format!("`std.debug.{name}` first value"), span))?;
                let ty = self
                    .expr_type_robust(&first.value)
                    .or_else(|| self.ty(&first.value).ok())
                    .unwrap_or(CType::Int);
                let left = self.coerce_expr(&first.value, ty)?;
                let right = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, ty)?,
                    None => return Err(self.unsupported(&format!("`std.debug.{name}` second value"), span)),
                };
                let cmp = self.eq_code(ty, &left, &right);
                let cond = if name == "assertEq" { cmp } else { format!("(!({cmp}))") };
                let msg = match args.get(2) {
                    Some(arg) => self.as_text(&arg.value)?,
                    None => format!("m_text({})", c_string_literal(&format!("{name} failed"))),
                };
                Ok(Some(format!("m_assert({cond}, {msg})")))
            }
            "assertNear" => {
                let left = self.coerce_expr(&args[0].value, CType::Float)?;
                let right = self.coerce_expr(&args[1].value, CType::Float)?;
                let eps = self.coerce_expr(&args[2].value, CType::Float)?;
                let msg = match args.get(3) {
                    Some(arg) => self.as_text(&arg.value)?,
                    None => "m_text(\"assertNear failed\")".into(),
                };
                Ok(Some(format!("m_assert(((({left}) - ({right})) <= ({eps}) && (({right}) - ({left})) <= ({eps})), {msg})")))
            }
            "dump" | "trace" | "print" => {
                let arg = args
                    .get(0)
                    .ok_or_else(|| self.unsupported(&format!("`std.debug.{name}` value"), span))?;
                let ty = self
                    .expr_type_robust(&arg.value)
                    .or_else(|| self.ty(&arg.value).ok())
                    .unwrap_or(CType::Int);
                let code = self.expr(&arg.value)?;
                let formatted = self
                    .format_expr(ty, &code)
                    .ok_or_else(|| self.unsupported("dumping this value type", span))?;
                if name == "dump" || name == "trace" {
                    Ok(Some(formatted))
                } else {
                    Ok(Some(format!("(m_print_text({formatted}), 0)")))
                }
            }
            "stackDepth" => Ok(Some("INT64_C(0)".into())),
            "breakpoint" => Ok(Some("0".into())),
            _ => Ok(None),
        }
    }

    fn call_std_bench(
        &mut self,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        match name {
            "nowNanos" => Ok(Some("m_rt_host_now_nanos()".into())),
            "blackBox" => Ok(Some(self.expr(&args[0].value)?)),
            "measure" | "measureAverage" => {
                let count = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported(&format!("`std.bench.{name}` count"), span)),
                };
                let closure = self.closure_arg(&args[1], span)?;
                let call = Self::closure_call_expr("function", "", "void", "");
                let ret = if name == "measure" { "int64_t" } else { "double" };
                let body = if name == "measure" {
                    "    return (end >= start) ? (end - start) : 0;".to_string()
                } else {
                    "    double elapsed = (double)(end - start); return count > 0 ? elapsed / (double)count : elapsed;".to_string()
                };
                let helper = self.add_helper(format!("static {ret} @H@(int64_t count, MClosure function) {{\n    int64_t start = m_rt_host_now_nanos();\n    for (int64_t i = 0; i < count; i++) {call};\n    int64_t end = m_rt_host_now_nanos();\n{body}\n}}\n"));
                Ok(Some(format!("{helper}({count}, {closure})")))
            }
            "run" | "report" => {
                let label = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported(&format!("`std.bench.{name}` label"), span)),
                };
                let (count, closure_arg) = if args.len() >= 3 {
                    let count = self.coerce_expr(&args[1].value, CType::Int)?;
                    (count, args[2].clone())
                } else {
                    ("1".to_string(), args[1].clone())
                };
                let closure = self.closure_arg(&closure_arg, span)?;
                let call = Self::closure_call_expr("function", "", "void", "");
                let helper = self.add_helper(format!("static MStr *@H@(MStr *name, int64_t count, MClosure function) {{\n    int64_t start = m_rt_host_now_nanos();\n    for (int64_t i = 0; i < count; i++) {call};\n    int64_t elapsed = m_rt_host_now_nanos() - start; if (elapsed < 0) elapsed = 0;\n    return m_concat(name, m_concat(m_text(\": \"), m_concat(m_text_of_int(elapsed / (count > 0 ? count : 1)), m_text(\" ns\"))));\n}}\n"));
                Ok(Some(format!("{helper}({label}, {count}, {closure})")))
            }
            _ => Ok(None),
        }
    }

    fn call_std_gui(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("`std.gui.{name}` argument {index}"), span)),
            }
        };
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(&format!("`std.gui.{name}` argument {index}"), span)),
            }
        };
        match name {
            "label" => {
                let text = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_ext_gui_label({text})")))
            }
            "button" | "textField" => {
                let id = text_arg(self, 0)?;
                let text = text_arg(self, 1)?;
                let func = if name == "button" {
                    "m_rt_ext_gui_button"
                } else {
                    "m_rt_ext_gui_text_field"
                };
                Ok(Some(format!("{func}({id}, {text})")))
            }
            "checkbox" => {
                let id = text_arg(self, 0)?;
                let checked = match args.get(1) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Bool)?,
                    None => return Err(self.unsupported("`std.gui.checkbox` checked", span)),
                };
                Ok(Some(format!("m_rt_ext_gui_checkbox({id}, {checked})")))
            }
            "column" | "row" | "stack" => {
                let list_arg = args
                    .get(0)
                    .ok_or_else(|| self.unsupported("`std.gui` children", span))?;
                let list_ty = self
                    .expr_type_robust(&list_arg.value)
                    .or_else(|| self.ty(&list_arg.value).ok())
                    .ok_or_else(|| self.unsupported("`std.gui` children type", span))?;
                let (_, _, list_c, _) = self
                    .list_info(list_ty)
                    .ok_or_else(|| self.unsupported("`std.gui` children type", span))?;
                let children = self.expr(&list_arg.value)?;
                let func = match name {
                    "column" => "m_rt_ext_gui_column",
                    "row" => "m_rt_ext_gui_row",
                    _ => "m_rt_ext_gui_stack",
                };
                let helper = self.add_helper(format!("static MJson *@H@({list_c} children) {{\n    MJsonList list; list.len = children.len; list.items = children.items;\n    return {func}(list);\n}}\n"));
                Ok(Some(format!("{helper}({children})")))
            }
            "spacer" => Ok(Some("m_rt_ext_gui_spacer()".into())),
            "divider" => Ok(Some("m_rt_ext_gui_divider()".into())),
            "padding" | "spacing" | "width" | "height" | "grow" => {
                let node = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Json)?,
                    None => return Err(self.unsupported(&format!("`std.gui.{name}` node"), span)),
                };
                let amount = int_arg(self, 1)?;
                Ok(Some(format!("m_rt_ext_gui_{name}({node}, {amount})")))
            }
            "background" => {
                let node = self.coerce_expr(&args[0].value, CType::Json)?;
                let color = text_arg(self, 1)?;
                Ok(Some(format!("m_rt_ext_gui_background({node}, {color})")))
            }
            "layout" => {
                let node = self.coerce_expr(&args[0].value, CType::Json)?;
                let width = int_arg(self, 1)?;
                let height = int_arg(self, 2)?;
                let Some(pe) = self.main_enums.get("ParseError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::Json, self.enum_ctype(pe));
                let err = self.ext_error_value("ParseError", "Invalid", "error ? error : m_text(\"layout failed\")");
                let helper = self.add_res_helper(id, "MJson *node, int64_t width, int64_t height", &format!("    MJson *out = NULL; MStr *error = NULL;\n    if (m_rt_ext_gui_layout(node, width, height, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({node}, {width}, {height})")))
            }
            "renderText" => {
                let node = self.coerce_expr(&args[0].value, CType::Json)?;
                Ok(Some(format!("m_rt_ext_gui_render_text({node})")))
            }
            "renderSvg" => {
                let node = self.coerce_expr(&args[0].value, CType::Json)?;
                let theme = text_arg(self, 1)?;
                Ok(Some(format!("m_rt_ext_gui_render_svg({node}, {theme})")))
            }
            "hitTest" => {
                let node = self.coerce_expr(&args[0].value, CType::Json)?;
                let x = int_arg(self, 1)?;
                let y = int_arg(self, 2)?;
                let opt = self.option_type(CType::Json);
                let helper = self.add_helper(format!("static mopt_{opt} @H@(MJson *layout, int64_t x, int64_t y) {{\n    MJson *hit = m_rt_ext_gui_hit_test(layout, x, y);\n    if (hit) return m_opt_{opt}_some(hit);\n    return m_opt_{opt}_none();\n}}\n"));
                Ok(Some(format!("{helper}({node}, {x}, {y})")))
            }
            "dispatch" => {
                let node = self.coerce_expr(&args[0].value, CType::Json)?;
                let event = self.coerce_expr(&args[1].value, CType::Json)?;
                Ok(Some(format!("m_rt_ext_gui_dispatch({node}, {event})")))
            }
            "renderTextWidth" => Ok(None),
            _ => Ok(None),
        }
    }

    fn call_std_media(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(&format!("`std.media.{name}` argument {index}"), span)),
            }
        };
        let bytes_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::IntList),
                None => Err(this.unsupported(&format!("`std.media.{name}` bytes argument"), span)),
            }
        };
        match name {
            "newImage" | "newImageFilled" | "imageFromRgba" | "imageFromPpm" | "imageFromBmp" | "loadImage" => {
                let Some(me) = self.main_enums.get("MediaError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::Ext(ExtType::Image), self.enum_ctype(me));
                let err = self.ext_error_value("MediaError", "InvalidInput", "error ? error : m_text(\"image failed\")");
                let (params, call, codes): (String, String, Vec<String>) = match name {
                    "newImage" => {
                        let w = int_arg(self, 0)?;
                        let h = int_arg(self, 1)?;
                        ("int64_t width, int64_t height".into(), "m_rt_ext_image_new(width, height, &out, &error)".into(), vec![w, h])
                    }
                    "newImageFilled" => {
                        let mut values = Vec::new();
                        for i in 0..6 {
                            values.push(int_arg(self, i)?);
                        }
                        let call = format!("m_rt_ext_image_new_filled({}, &out, &error)", values.join(", "));
                        ("int64_t width, int64_t height, int64_t r, int64_t g, int64_t b, int64_t a".into(), call, values)
                    }
                    "imageFromRgba" => {
                        let w = int_arg(self, 0)?;
                        let h = int_arg(self, 1)?;
                        let bytes = bytes_arg(self, 2)?;
                        ("int64_t width, int64_t height, MIntList bytes".into(), "m_rt_ext_image_from_rgba(width, height, bytes, &out, &error)".into(), vec![w, h, bytes])
                    }
                    "imageFromPpm" => {
                        let bytes = bytes_arg(self, 0)?;
                        ("MIntList bytes".into(), "m_rt_ext_image_from_ppm(bytes, &out, &error)".into(), vec![bytes])
                    }
                    "imageFromBmp" => {
                        let bytes = bytes_arg(self, 0)?;
                        ("MIntList bytes".into(), "m_rt_ext_image_from_bmp(bytes, &out, &error)".into(), vec![bytes])
                    }
                    _ => {
                        let path = match args.get(0) {
                            Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                            None => return Err(self.unsupported("`std.media.loadImage` path", span)),
                        };
                        ("MStr *path".into(), "m_rt_ext_image_load(path, &out, NULL, &error)".into(), vec![path])
                    }
                };
                let helper = self.add_res_helper(id, &params, &format!("    MRtImage *out = NULL; MStr *error = NULL;\n    if ({call}) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({})", codes.join(", "))))
            }
            "encodeWav" => {
                let Some(me) = self.main_enums.get("MediaError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::IntList, self.enum_ctype(me));
                let sample_arg = args
                    .get(0)
                    .ok_or_else(|| self.unsupported("`std.media.encodeWav` samples", span))?;
                let list_ty = self
                    .expr_type_robust(&sample_arg.value)
                    .or_else(|| self.ty(&sample_arg.value).ok())
                    .ok_or_else(|| self.unsupported("`std.media.encodeWav` samples type", span))?;
                let (_, _, list_c, _) = self
                    .list_info(list_ty)
                    .ok_or_else(|| self.unsupported("`std.media.encodeWav` sample list", span))?;
                let samples = self.expr(&sample_arg.value)?;
                let rate = int_arg(self, 1)?;
                let err = self.ext_error_value("MediaError", "InvalidInput", "error ? error : m_text(\"wav failed\")");
                let helper = self.add_res_helper(id, &format!("{list_c} samples, int64_t sample_rate"), &format!("    MIntList out = {{0}}; MStr *error = NULL;\n    if (m_rt_ext_wav_encode(samples.items, samples.len, sample_rate, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({samples}, {rate})")))
            }
            "wavSampleRate" | "wavChannels" | "wavSamples" => {
                let Some(me) = self.main_enums.get("MediaError").copied() else {
                    return Ok(None);
                };
                let bytes = bytes_arg(self, 0)?;
                let err = self.ext_error_value("MediaError", "InvalidInput", "error ? error : m_text(\"wav decode failed\")");
                if name == "wavSamples" {
                    let float_list = self.intern_list(CType::Float);
                    let (_, prefix, list_c, _) = self.list_info(float_list).unwrap();
                    let id = self.result_type(float_list, self.enum_ctype(me));
                    let helper = self.add_res_helper(id, "MIntList bytes", &format!("    int64_t rate = 0, channels = 0; MIntList raw = {{0}}; MStr *error = NULL;\n    if (!m_rt_ext_wav_decode(bytes, &rate, &channels, &raw, &error)) return m_res_{id}_err({err});\n    {list_c} out = {prefix}_empty();\n    for (size_t i = 0; i < raw.len; i++) {{ double sample = (double)raw.items[i] / 32768.0; {prefix}_push(&out, sample); }}\n    return m_res_{id}_ok(out);"));
                    Ok(Some(format!("{helper}({bytes})")))
                } else {
                    let id = self.result_type(CType::Int, self.enum_ctype(me));
                    let field = if name == "wavSampleRate" { "rate" } else { "channels" };
                    let helper = self.add_res_helper(id, "MIntList bytes", &format!("    int64_t rate = 0, channels = 0; MIntList raw = {{0}}; MStr *error = NULL;\n    if (!m_rt_ext_wav_decode(bytes, &rate, &channels, &raw, &error)) return m_res_{id}_err({err});\n    return m_res_{id}_ok({field});"));
                    Ok(Some(format!("{helper}({bytes})")))
                }
            }
            _ => Ok(None),
        }
    }

    fn call_std_db(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        match name {
            "inMemory" => Ok(Some("m_rt_ext_db_new()".into())),
            "isAvailable" => Ok(Some("true".into())),
            "open" | "openPersistent" | "fromJson" => {
                let Some(de) = self.main_enums.get("DbError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::Ext(ExtType::Database), self.enum_ctype(de));
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported(&format!("`std.db.{name}` argument"), span)),
                };
                let err = self.ext_error_value("DbError", "InvalidInput", "error ? error : m_text(\"database failed\")");
                let call = if name == "fromJson" {
                    "m_rt_ext_db_from_json(text, &out, &error)".to_string()
                } else {
                    format!("m_rt_ext_db_open(text, {}, &out, &error)", if name == "openPersistent" { "true" } else { "false" })
                };
                let helper = self.add_res_helper(id, "MStr *text", &format!("    MRtDatabase *out = NULL; MStr *error = NULL;\n    if ({call}) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({text})")))
            }
            _ => Ok(None),
        }
    }
}
