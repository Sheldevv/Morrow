// Extended standard-library namespace calls for the native backend.
impl<'a> Codegen<'a> {
    fn ext_error_value(&self, enum_name: &str, preferred: &str, message: &str) -> String {
        let Some(index) = self.main_enums.get(enum_name).copied() else {
            return "0".to_string();
        };
        let def = &self.enums[index];
        let variant = if def.variants.contains_key(preferred) {
            preferred.to_string()
        } else {
            def.variants.keys().next().cloned().unwrap_or_else(|| "Other".into())
        };
        let tag = self
            .enum_tag_name(index, &variant)
            .unwrap_or_else(|| "0".into());
        let c_name = def.c_name.clone();
        if def
            .variant_fields
            .get(&variant)
            .is_some_and(|fields| !fields.is_empty())
        {
            let field = def
                .variant_fields
                .get(&variant)
                .and_then(|f| f.first())
                .map(|(n, _)| sanitize(n))
                .unwrap_or_else(|| "message".into());
            format!(
                "(({c_name}){{ .tag = {tag}, .u.v_{}.f_{field} = {message} }})",
                sanitize(&variant)
            )
        } else {
            format!("(({c_name}){{ .tag = {tag} }})")
        }
    }

    fn type_label(&self, ty: CType) -> String {
        match ty {
            CType::Int => "Int".into(),
            CType::Float => "Float".into(),
            CType::Bool => "Bool".into(),
            CType::Text => "Text".into(),
            CType::Unit => "Unit".into(),
            CType::Json => "Json".into(),
            CType::DateTime => "DateTime".into(),
            CType::Duration => "Duration".into(),
            CType::Ext(ExtType::Image) => "Image".into(),
            CType::Ext(ExtType::Database) => "Database".into(),
            CType::Ext(ExtType::AtomicInt) => "AtomicInt".into(),
            CType::Ext(ExtType::TaskQueue) => "TaskQueue".into(),
            CType::Struct(index) => self.structs[index].name.clone(),
            CType::Enum(index) | CType::PayloadEnum(index) => self.enums[index].name.clone(),
            CType::TextList | CType::IntList | CType::List(_) | CType::StructList(_) => {
                "List".into()
            }
            CType::Option(_) => "Option".into(),
            CType::Result(_) => "Result".into(),
            CType::Map(_) => "Map".into(),
            CType::Set(_) => "Set".into(),
            CType::Queue(_) => "Queue".into(),
            CType::Stack(_) => "Stack".into(),
            CType::Deque(_) => "Deque".into(),
            CType::Iterator(_) => "Iterator".into(),
            CType::Range => "Range".into(),
            _ => "Unknown".into(),
        }
    }

    fn prepare_call_args(
        &mut self,
        label: &str,
        params: &[CType],
        defaults: &[Option<Expr>],
        variadic: bool,
        names: &[String],
        args: &[Arg],
        span: Span,
    ) -> Cg<Vec<String>> {
        let fixed = if variadic { params.len().saturating_sub(1) } else { params.len() };
        if variadic && params.is_empty() {
            return Err(self.unsupported(&format!("variadic call `{label}`"), span));
        }
        let mut slots: Vec<Option<usize>> = vec![None; fixed];
        let mut rest: Vec<usize> = Vec::new();
        let mut next_pos = 0usize;
        for (ai, arg) in args.iter().enumerate() {
            if let Some(name) = &arg.name {
                let Some(idx) = names.iter().position(|n| n == name) else {
                    return Err(self.unsupported(&format!("unknown named argument `{name}` in `{label}`"), arg.value.span));
                };
                if idx < fixed {
                    if slots[idx].is_some() {
                        return Err(self.unsupported(&format!("duplicate named argument `{name}`"), arg.value.span));
                    }
                    slots[idx] = Some(ai);
                } else if variadic {
                    rest.push(ai);
                } else {
                    return Err(self.unsupported(&format!("named argument `{name}` in `{label}`"), arg.value.span));
                }
            } else {
                while next_pos < fixed && slots[next_pos].is_some() {
                    next_pos += 1;
                }
                if next_pos < fixed {
                    slots[next_pos] = Some(ai);
                    next_pos += 1;
                } else if variadic {
                    rest.push(ai);
                } else {
                    return Err(Diagnostic::error("N001", format!("`{label}` takes {fixed} argument(s), found {}", args.len()), span));
                }
            }
        }
        let mut values = Vec::new();
        for i in 0..fixed {
            if let Some(ai) = slots[i] {
                if matches!(args[ai].value.kind, ExprKind::Spread(_)) {
                    return Err(self.unsupported(&format!("a spread argument for `{label}` parameter {i}"), args[ai].value.span));
                }
                values.push(self.coerce_expr(&args[ai].value, params[i])?);
            } else if let Some(def) = defaults.get(i).and_then(|d| d.as_ref()) {
                values.push(self.coerce_expr(def, params[i])?);
            } else {
                return Err(Diagnostic::error("N001", format!("`{label}` needs argument {i}"), span));
            }
        }
        if variadic {
            let list_ty = params[params.len() - 1];
            let Some((elem, prefix, c_name, _)) = self.list_info(list_ty) else {
                return Err(self.unsupported(&format!("the variadic parameter of `{label}`"), span));
            };
            let temp = self.bind("variadic", list_ty);
            self.line(&format!("{c_name} {temp} = {prefix}_empty();"));
            let elem_c = self.c_type_name(elem);
            for ai in rest {
                let arg = &args[ai];
                if let ExprKind::Spread(inner) = &arg.value.kind {
                    let inner_code = self.expr(inner)?;
                    let inner_ty = self.ty(inner)?;
                    let Some((inner_elem, _, _, _)) = self.list_info(inner_ty) else {
                        return Err(self.unsupported(&format!("the spread argument of `{label}`"), arg.value.span));
                    };
                    self.counter += 1;
                    let n = self.counter;
                    let idx_name = format!("mv_var_i_{n}");
                    let item_name = format!("mv_var_{n}");
                    let value = self.coerce_code_dynamic(&format!("({inner_code}).items[{idx_name}]"), inner_elem, elem, arg.value.span)?;
                    self.line(&format!("for (size_t {idx_name} = 0; {idx_name} < ({inner_code}).len; {idx_name}++) {{"));
                    self.indent += 1;
                    self.line(&format!("{elem_c} {item_name} = {value};"));
                    self.line(&format!("{prefix}_push(&{temp}, {item_name});"));
                    self.indent -= 1;
                    self.line("}");
                } else {
                    let value = self.coerce_expr(&arg.value, elem)?;
                    self.counter += 1;
                    let item_name = format!("mv_var_{}", self.counter);
                    self.line(&format!("{elem_c} {item_name} = {value};"));
                    self.line(&format!("{prefix}_push(&{temp}, {item_name});"));
                }
            }
            values.push(temp);
        }
        Ok(values)
    }

    fn isolate_result_type(&self, args: &[Arg]) -> Option<CType> {
        let arg = args.first()?;
        let (ok, err) = match &arg.value.kind {
            ExprKind::Closure { body, .. } => {
                let ok = self.expr_type_robust(body).or_else(|| self.ty(body).ok())?;
                let err = self.closure_throw_type(body)?;
                (ok, err)
            }
            _ => match self.ty(&arg.value).ok()? {
                CType::Function(id) => {
                    let sig = self.fn_type(id);
                    (sig.ret, self.closure_throw_type(&arg.value)?)
                }
                _ => return None,
            },
        };
        Some(CType::Result(self.result_type(ok, err)))
    }

    fn closure_throw_type(&self, body: &Expr) -> Option<CType> {
        match &body.kind {
            ExprKind::Block(block) => block
                .tail
                .as_ref()
                .and_then(|tail| self.closure_throw_type(tail)),
            _ => self.infer_throw_type(body),
        }
    }

    fn isolate_call(&mut self, arg: &Arg, span: Span) -> Cg<String> {
        let result_ty = self
            .isolate_result_type(std::slice::from_ref(arg))
            .ok_or_else(|| self.unsupported("this `isolate` closure", span))?;
        let CType::Result(rid) = result_ty else {
            return Err(self.unsupported("this `isolate` result", span));
        };
        let (ok_ty, err_ty) = self.result_types.borrow()[rid];
        let closure = self.expr(&arg.value)?;
        let ok_c = self.c_type_name(ok_ty);
        self.counter += 1;
        let id = self.counter;
        let temp = format!("m_iso_{id}");
        let frame = format!("m_iso_frame_{id}");
        let init = self.default_code(result_ty)?;
        self.line(&format!("{} {temp} = {init};", self.c_type_name(result_ty)));
        self.line("{");
        self.indent += 1;
        self.line(&format!("MClosure m_iso_closure_{id} = {closure};"));
        self.line(&format!("MRtTryFrame {frame};"));
        self.line(&format!("{frame}.prev = m_rt_try_top;"));
        self.line(&format!("m_rt_try_top = &{frame};"));
        self.line(&format!("if (setjmp({frame}.env) == 0) {{"));
        self.indent += 1;
        let call = Self::closure_call_expr(&format!("m_iso_closure_{id}"), "", &ok_c, "");
        if ok_ty == CType::Unit {
            self.line(&format!("{call};"));
            self.line(&format!("m_rt_try_top = {frame}.prev;"));
            self.line(&format!("{temp} = m_res_{rid}_ok(0);"));
        } else {
            self.line(&format!("{ok_c} m_iso_value_{id} = {call};"));
            self.line(&format!("m_rt_try_top = {frame}.prev;"));
            self.line(&format!("{temp} = m_res_{rid}_ok(m_iso_value_{id});"));
        }
        self.indent -= 1;
        self.line("} else {");
        self.indent += 1;
        let unpacked = self.unpack_error_expr(err_ty, "m_rt_cur_error");
        self.line(&format!("{temp} = m_res_{rid}_err({unpacked});"));
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("}");
        Ok(temp)
    }

    fn call_std_ext(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Cg<Option<String>> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(
                    &format!("`std.{namespace}.{name}` argument {index}"),
                    span,
                )),
            }
        };
        let int_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Int),
                None => Err(this.unsupported(
                    &format!("`std.{namespace}.{name}` argument {index}"),
                    span,
                )),
            }
        };
        match namespace {
            "crypto" => self.call_std_crypto(name, args, span),
            "data" => self.call_std_data(name, args, span),
            "time" => match name {
                "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes" | "fromHours" => {
                    let value = int_arg(self, 0)?;
                    let expr = match name {
                        "fromNanos" => value,
                        "fromMillis" => format!("m_mul_int({value}, INT64_C(1000000))"),
                        "fromSeconds" => format!("m_mul_int({value}, INT64_C(1000000000))"),
                        "fromMinutes" => format!("m_mul_int({value}, INT64_C(60000000000))"),
                        _ => format!("m_mul_int({value}, INT64_C(3600000000000))"),
                    };
                    Ok(Some(expr))
                }
                "dateTimeFromParts" => {
                    let mut values = Vec::new();
                    for i in 0..6 {
                        values.push(int_arg(self, i)?);
                    }
                    let Some(_pe) = self.main_enums.get("ParseError").copied() else {
                        return Ok(None);
                    };
                    let id = self.result_type(
                        CType::DateTime,
                        self.enum_ctype(self.main_enums["ParseError"]),
                    );
                    let err = self.ext_error_value(
                        "ParseError",
                        "Invalid",
                        "error ? error : m_text(\"invalid date\")",
                    );
                    let helper = self.add_res_helper(id, "int64_t year, int64_t month, int64_t day, int64_t hour, int64_t minute, int64_t second", &format!("    MDateTime out; MStr *error = NULL;\n    if (m_rt_datetime_from_parts(year, month, day, hour, minute, second, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                    Ok(Some(format!("{helper}({})", values.join(", "))))
                }
                _ => Ok(None),
            },
            "concurrent" => self.call_std_concurrent(name, args, span),
            "reflect" => self.call_std_reflect(name, args, span),
            "debug" => self.call_std_debug(name, args, span),
            "bench" => self.call_std_bench(name, args, span),
            "gui" => self.call_std_gui(name, args, span),
            "media" => self.call_std_media(name, args, span),
            "db" => self.call_std_db(name, args, span),
            "sys" => match name {
                "cpuCount" => Ok(Some("m_rt_sys_cpu_count()".into())),
                "tempDir" => Ok(Some("m_rt_sys_temp_dir()".into())),
                "processId" => Ok(Some("m_rt_sys_process_id()".into())),
                "monotonicMillis" | "nowMillis" => {
                    Ok(Some("(m_rt_host_now_nanos() / INT64_C(1000000))".into()))
                }
                "sleep" => {
                    let ms = int_arg(self, 0)?;
                    Ok(Some(format!("(m_rt_host_sleep_millis({ms}), 0)")))
                }
                "env" => {
                    let key = text_arg(self, 0)?;
                    let opt = self.option_type(CType::Text);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MStr *name) {{\n    MStr *out = NULL;\n    if (m_rt_sys_env_get(name, &out)) return m_opt_{opt}_some(out);\n    return m_opt_{opt}_none();\n}}\n"));
                    Ok(Some(format!("{helper}({key})")))
                }
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }

    fn call_std_crypto(&mut self, name: &str, args: &[Arg], span: Span) -> Cg<Option<String>> {
        let text_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::Text),
                None => Err(this.unsupported(&format!("`std.crypto.{name}` argument {index}"), span)),
            }
        };
        let list_arg = |this: &mut Self, index: usize| -> Cg<String> {
            match args.get(index) {
                Some(arg) => this.coerce_expr(&arg.value, CType::IntList),
                None => Err(this.unsupported(&format!("`std.crypto.{name}` bytes argument"), span)),
            }
        };
        match name {
            "sha1" | "sha256" | "sha512" | "hexEncode" => {
                let value = text_arg(self, 0)?;
                let func = match name {
                    "sha1" => "m_rt_sha1",
                    "sha256" => "m_rt_sha256",
                    "sha512" => "m_rt_sha512",
                    _ => "m_rt_crypto_hex_encode",
                };
                Ok(Some(format!("{func}({value})")))
            }
            "sha1Bytes" | "sha256Bytes" | "sha512Bytes" => {
                let value = list_arg(self, 0)?;
                let func = match name {
                    "sha1Bytes" => "m_rt_sha1_bytes",
                    "sha256Bytes" => "m_rt_sha256_bytes",
                    _ => "m_rt_sha512_bytes",
                };
                Ok(Some(format!("{func}({value})")))
            }
            "hmacSha256" => {
                let key = text_arg(self, 0)?;
                let message = text_arg(self, 1)?;
                Ok(Some(format!("m_rt_hmac_sha256({key}, {message})")))
            }
            "hmacSha256Bytes" => {
                let key = list_arg(self, 0)?;
                let message = list_arg(self, 1)?;
                Ok(Some(format!("m_rt_hmac_sha256_bytes({key}, {message})")))
            }
            "crc32" => {
                let value = list_arg(self, 0)?;
                Ok(Some(format!("m_rt_crc32({value})")))
            }
            "crc32Text" => {
                let value = text_arg(self, 0)?;
                Ok(Some(format!("m_rt_crc32_text({value})")))
            }
            "constantTimeEquals" => {
                let a = text_arg(self, 0)?;
                let b = text_arg(self, 1)?;
                Ok(Some(format!("m_rt_constant_time_equals({a}, {b})")))
            }
            "constantTimeEqualsBytes" => {
                let a = list_arg(self, 0)?;
                let b = list_arg(self, 1)?;
                Ok(Some(format!("m_rt_constant_time_equals_bytes({a}, {b})")))
            }
            "hexDecode" => {
                let value = text_arg(self, 0)?;
                let Some(pe) = self.main_enums.get("ParseError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::IntList, self.enum_ctype(pe));
                let err = self.ext_error_value(
                    "ParseError",
                    "Invalid",
                    "error ? error : m_text(\"invalid hex\")",
                );
                let helper = self.add_res_helper(id, "MStr *text", &format!("    MIntList out = {{0}}; MStr *error = NULL;\n    if (m_rt_crypto_hex_decode(text, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({value})")))
            }
            "randomBytes" => {
                let count = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("`std.crypto.randomBytes` argument", span)),
                };
                let Some(io) = self.main_enums.get("IOError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::IntList, self.enum_ctype(io));
                let helper = self.add_res_helper(id, "int64_t count", &format!("    MIntList out = {{0}}; MStr *error = NULL;\n    if (m_rt_crypto_random_bytes(count, &out, &error)) return m_res_{id}_ok(out);\n    MRtIoError io = {{0}}; m_rt_io_set_other(&io, error ? error->data : \"random failure\");\n    return m_res_{id}_err(m_rt_gen_io_error(io));"));
                Ok(Some(format!("{helper}({count})")))
            }
            _ => Ok(None),
        }
    }
}
