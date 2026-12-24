impl<'a> Codegen<'a> {
    /// Result type for an extended standard-library call, used to infer chained methods.
    fn std_call_result_type(&self, namespace: &str, name: &str, args: &[Arg]) -> Option<CType> {
        let parse_err = || self.main_enums.get("ParseError").map(|i| self.enum_ctype(*i));
        let json_err = || self.main_enums.get("JsonError").map(|i| self.enum_ctype(*i));
        let io_err = || self.main_enums.get("IOError").map(|i| self.enum_ctype(*i));
        let media_err = || self.main_enums.get("MediaError").map(|i| self.enum_ctype(*i));
        let db_err = || self.main_enums.get("DbError").map(|i| self.enum_ctype(*i));
        let result = |ok: CType, err: Option<CType>| Some(CType::Result(self.result_type(ok, err?)));
        match (namespace, name) {
            ("crypto", "sha1" | "sha256" | "sha512" | "hexEncode" | "hmacSha256") => Some(CType::Text),
            ("crypto", "sha1Bytes" | "sha256Bytes" | "sha512Bytes" | "hmacSha256Bytes") => Some(CType::Text),
            ("crypto", "crc32" | "crc32Text") => Some(CType::Int),
            ("crypto", "constantTimeEquals" | "constantTimeEqualsBytes") => Some(CType::Bool),
            ("crypto", "hexDecode") => result(CType::IntList, parse_err()),
            ("crypto", "randomBytes") => result(CType::IntList, io_err()),
            ("data", "parseCsv") | ("data", "parseCsvWith") => {
                let inner = self.intern_list(CType::TextList);
                result(inner, parse_err())
            }
            ("data", "parseToml" | "parseXml") => result(CType::Json, parse_err()),
            ("data", "formatToml" | "formatXml") => result(CType::Text, parse_err()),
            ("data", "formatCsv" | "formatCsvWith" | "xmlEscape" | "xmlUnescape" | "writeCsvRow") => Some(CType::Text),
            ("data", "parseJsonLines") => {
                let inner = self.intern_list(CType::Json);
                result(inner, json_err())
            }
            ("time", "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes" | "fromHours") => Some(CType::Duration),
            ("time", "dateTimeFromParts") => result(CType::DateTime, parse_err()),
            ("time", "formatIso") => Some(CType::Text),
            ("time", "parseIso" | "fromParts") => result(CType::Int, parse_err()),
            ("time", "parseDate") => result(CType::DateTime, parse_err()),
            ("concurrent", "atomic") => Some(CType::Ext(ExtType::AtomicInt)),
            ("concurrent", "taskQueue") => Some(CType::Ext(ExtType::TaskQueue)),
            ("concurrent", "workerCount") => Some(CType::Int),
            ("concurrent", "channel") => Some(CType::Ext(ExtType::Channel(self.intern_elem(CType::Int)))),
            ("concurrent", "mutex") => Some(CType::Ext(ExtType::Mutex(self.intern_elem(CType::Int)))),
            ("concurrent", "parallelMap") => {
                let list_ty = args.first().and_then(|a| self.expr_type_robust(&a.value)).or_else(|| args.first().and_then(|a| self.ty(&a.value).ok()))?;
                let (elem, _, _, _) = self.list_info(list_ty)?;
                let _ = elem;
                if args.len() >= 2 {
                    if let Ok(CType::Function(fid)) = self.ty(&args[1].value) {
                        let ret = self.fn_type(fid).ret;
                        return Some(self.intern_list(ret));
                    }
                }
                Some(list_ty)
            }
            ("reflect", "typeName" | "valueKind") => Some(CType::Text),
            ("reflect", "fields" | "methodNames") => Some(CType::TextList),
            ("reflect", "fieldCount") => Some(CType::Int),
            ("reflect", "getField") => Some(CType::Option(self.option_type(CType::Json))),
            ("reflect", "hasField" | "hasMethod" | "isStruct" | "isEnum") => Some(CType::Bool),
            ("reflect", "enumVariant") => Some(CType::Option(self.option_type(CType::Text))),
            ("reflect", "valueToJson") => result(CType::Json, json_err()),
            ("debug", "dump" | "trace") => Some(CType::Text),
            ("debug", "stackDepth") => Some(CType::Int),
            ("debug", "assert" | "assertEq" | "assertNotEqual" | "assertNear" | "print" | "breakpoint") => Some(CType::Unit),
            ("bench", "blackBox") => args.first().and_then(|a| self.expr_type_robust(&a.value)).or_else(|| args.first().and_then(|a| self.ty(&a.value).ok())),
            ("bench", "nowNanos" | "measure") => Some(CType::Int),
            ("bench", "measureAverage") => Some(CType::Float),
            ("bench", "run" | "report") => Some(CType::Text),
            ("gui", "label" | "button" | "textField" | "checkbox" | "column" | "row" | "stack" | "spacer" | "divider" | "padding" | "spacing" | "width" | "height" | "grow" | "background" | "dispatch") => Some(CType::Json),
            ("gui", "renderText" | "renderSvg") => Some(CType::Text),
            ("gui", "layout") => result(CType::Json, parse_err()),
            ("gui", "hitTest") => Some(CType::Option(self.option_type(CType::Json))),
            ("media", "newImage" | "newImageFilled" | "imageFromRgba" | "imageFromPpm" | "imageFromBmp" | "loadImage") => result(CType::Ext(ExtType::Image), media_err()),
            ("media", "encodeWav") => result(CType::IntList, media_err()),
            ("media", "wavSamples") => {
                let inner = self.intern_list(CType::Float);
                result(inner, media_err())
            }
            ("media", "wavSampleRate" | "wavChannels") => result(CType::Int, media_err()),
            ("db", "inMemory") => Some(CType::Ext(ExtType::Database)),
            ("db", "open" | "openPersistent" | "fromJson") => result(CType::Ext(ExtType::Database), db_err()),
            ("db", "isAvailable") => Some(CType::Bool),
            ("sys", "cpuCount" | "processId" | "monotonicMillis" | "nowMillis") => Some(CType::Int),
            ("sys", "tempDir") => Some(CType::Text),
            ("sys", "env") => Some(CType::Option(self.option_type(CType::Text))),
            ("sys", "sleep") => Some(CType::Unit),
            ("cli", "bold" | "dim" | "italic" | "underline" | "red" | "green" | "yellow" | "blue" | "magenta" | "cyan" | "white" | "gray" | "clearLine" | "clearScreen" | "cursorUp" | "cursorDown" | "cursorToColumn" | "progressBar" | "spinner" | "table") => Some(CType::Text),
            ("cli", "colorEnabled" | "confirm") => Some(CType::Bool),
            _ => None,
        }
    }

    /// Static calls on `Duration` and `DateTime`.
    fn call_ext_static(&mut self, path: &[String], args: &[Arg], span: Span) -> Cg<Option<String>> {
        if path.len() != 2 {
            return Ok(None);
        }
        match (path[0].as_str(), path[1].as_str()) {
            ("Duration", "zero") => Ok(Some("m_rt_dur_zero()".into())),
            ("Duration", "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes" | "fromHours") => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("`Duration` constructor argument", span)),
                };
                let func = match path[1].as_str() {
                    "fromNanos" => "m_rt_dur_from_nanos",
                    "fromMillis" => "m_rt_dur_from_millis",
                    "fromSeconds" => "m_rt_dur_from_seconds",
                    "fromMinutes" => "m_rt_dur_from_minutes",
                    _ => "m_rt_dur_from_hours",
                };
                Ok(Some(format!("{func}({value})")))
            }
            ("DateTime", "unixEpoch") => Ok(Some("m_rt_datetime_epoch()".into())),
            ("DateTime", "now") => Ok(Some("m_rt_datetime_from_millis(m_rt_host_now_nanos() / INT64_C(1000000))".into())),
            ("DateTime", "fromMillis") => {
                let value = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("`DateTime.fromMillis` argument", span)),
                };
                Ok(Some(format!("m_rt_datetime_from_millis({value})")))
            }
            ("DateTime", "parse") => {
                let text = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("`DateTime.parse` argument", span)),
                };
                let Some(pe) = self.main_enums.get("ParseError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::DateTime, self.enum_ctype(pe));
                let err = self.ext_error_value("ParseError", "Invalid", "message ? message : m_text(\"invalid date\")");
                let helper = self.add_res_helper(id, "MStr *text", &format!("    MDateTime dt; MStr *message = NULL;\n    if (m_rt_datetime_parse_ex(text, false, &dt, &message)) return m_res_{id}_ok(dt);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({text})")))
            }
            ("DateTime", "fromParts") => {
                let mut values = Vec::new();
                for i in 0..6 {
                    match args.get(i) {
                        Some(arg) => values.push(self.coerce_expr(&arg.value, CType::Int)?),
                        None => return Err(self.unsupported("`DateTime.fromParts` argument", span)),
                    }
                }
                let Some(pe) = self.main_enums.get("ParseError").copied() else {
                    return Ok(None);
                };
                let id = self.result_type(CType::DateTime, self.enum_ctype(pe));
                let err = self.ext_error_value("ParseError", "Invalid", "message ? message : m_text(\"invalid date\")");
                let helper = self.add_res_helper(id, "int64_t year, int64_t month, int64_t day, int64_t hour, int64_t minute, int64_t second", &format!("    MDateTime out; MStr *message = NULL;\n    if (m_rt_datetime_from_parts(year, month, day, hour, minute, second, &out, &message)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({err});"));
                Ok(Some(format!("{helper}({})", values.join(", "))))
            }
            _ => Ok(None),
        }
    }

    fn duration_method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], span: Span) -> Cg<String> {
        let recv = self.expr(receiver)?;
        match name {
            "asNanos" => Ok(format!("m_rt_dur_as_nanos({recv})")),
            "asMillis" | "toMillis" => Ok(format!("m_rt_dur_as_millis({recv})")),
            "asSeconds" | "toSeconds" => Ok(format!("m_rt_dur_as_seconds({recv})")),
            "asMinutes" => Ok(format!("m_rt_dur_as_minutes({recv})")),
            "asHours" => Ok(format!("m_rt_dur_as_hours({recv})")),
            "asDays" => Ok(format!("m_rt_dur_as_days({recv})")),
            "asFloatSeconds" => Ok(format!("m_rt_dur_as_float_seconds({recv})")),
            "isZero" => Ok(format!("m_rt_dur_is_zero({recv})")),
            "isNegative" => Ok(format!("m_rt_dur_is_negative({recv})")),
            "abs" => Ok(format!("m_rt_dur_abs({recv})")),
            "negate" => Ok(format!("m_rt_dur_negate({recv})")),
            "plus" | "minus" => {
                let other = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Duration)?,
                    None => return Err(self.unsupported("`Duration` arithmetic argument", span)),
                };
                let func = if name == "plus" { "m_rt_dur_plus" } else { "m_rt_dur_minus" };
                Ok(format!("{func}({recv}, {other})"))
            }
            "multipliedBy" => {
                let factor = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Float)?,
                    None => return Err(self.unsupported("`Duration.multipliedBy` argument", span)),
                };
                Ok(format!("m_rt_dur_multiplied_by({recv}, {factor})"))
            }
            "toText" | "formatDuration" => Ok(format!("m_rt_dur_to_text({recv})")),
            "equals" => {
                let other = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Duration)?,
                    None => return Err(self.unsupported("`Duration.equals` argument", span)),
                };
                Ok(format!("m_rt_dur_eq({recv}, {other})"))
            }
            _ => Err(self.unsupported(&format!("method `{name}` on `Duration`"), span)),
        }
    }

    fn datetime_method_call(&mut self, receiver: &Expr, name: &str, args: &[Arg], span: Span) -> Cg<String> {
        let recv = self.expr(receiver)?;
        match name {
            "epochMillis" => Ok(format!("({recv}).millis")),
            "epochSeconds" => Ok(format!("(({recv}).millis / INT64_C(1000))")),
            "zoneOffsetMinutes" => Ok(format!("((int64_t)({recv}).offset_minutes)")),
            "year" | "month" | "day" | "hour" | "minute" | "second" | "millisecond"
            | "weekday" | "dayOfYear" => {
                Ok(format!("m_rt_datetime_part({recv}, \"{name}\")"))
            }
            "add" | "subtract" => {
                let dur = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Duration)?,
                    None => return Err(self.unsupported(&format!("`DateTime.{name}` argument"), span)),
                };
                let func = if name == "add" { "m_rt_datetime_add" } else { "m_rt_datetime_subtract" };
                Ok(format!("{func}({recv}, {dur})"))
            }
            "difference" => {
                let other = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::DateTime)?,
                    None => return Err(self.unsupported("`DateTime.difference` argument", span)),
                };
                Ok(format!("m_rt_datetime_difference_nanos({recv}, {other})"))
            }
            "isBefore" | "isAfter" => {
                let other = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::DateTime)?,
                    None => return Err(self.unsupported(&format!("`DateTime.{name}` argument"), span)),
                };
                let func = if name == "isBefore" { "m_rt_datetime_before" } else { "m_rt_datetime_after" };
                Ok(format!("{func}({recv}, {other})"))
            }
            "formatIso" => Ok(format!("m_rt_datetime_format_iso({recv})")),
            "format" => {
                let pattern = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Text)?,
                    None => return Err(self.unsupported("`DateTime.format` argument", span)),
                };
                Ok(format!("m_rt_datetime_format({recv}, {pattern})"))
            }
            "toUtc" => Ok(format!("m_rt_datetime_to_utc({recv})")),
            "withZoneOffset" => {
                let offset = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::Int)?,
                    None => return Err(self.unsupported("`DateTime.withZoneOffset` argument", span)),
                };
                Ok(format!("m_rt_datetime_with_offset({recv}, (int32_t)({offset}))"))
            }
            "equals" => {
                let other = match args.get(0) {
                    Some(arg) => self.coerce_expr(&arg.value, CType::DateTime)?,
                    None => return Err(self.unsupported("`DateTime.equals` argument", span)),
                };
                Ok(format!("m_rt_datetime_eq({recv}, {other})"))
            }
            "toText" => Ok(format!("m_rt_datetime_format_iso({recv})")),
            _ => Err(self.unsupported(&format!("method `{name}` on `DateTime`"), span)),
        }
    }

    fn ext_pointer_method_call(&mut self, receiver: &Expr, receiver_ty: CType, name: &str, args: &[Arg], span: Span) -> Cg<String> {
        let recv = self.expr(receiver)?;
        match receiver_ty {
            CType::Ext(ExtType::AtomicInt) => match name {
                "load" => Ok(format!("m_rt_ext_atomic_load({recv})")),
                "store" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("(m_rt_ext_atomic_store({recv}, {value}), 0)"))
                }
                "add" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("(m_rt_ext_atomic_add({recv}, {value}), m_rt_ext_atomic_load({recv}))"))
                }
                "sub" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("(m_rt_ext_atomic_add({recv}, -({value})), m_rt_ext_atomic_load({recv}))"))
                }
                "fetchAdd" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("m_rt_ext_atomic_fetch_add({recv}, {value})"))
                }
                "exchange" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("m_rt_ext_atomic_exchange({recv}, {value})"))
                }
                "compareExchange" => {
                    let expected = self.coerce_expr(&args[0].value, CType::Int)?;
                    let value = self.coerce_expr(&args[1].value, CType::Int)?;
                    Ok(format!("m_rt_ext_atomic_compare_exchange({recv}, {expected}, {value})"))
                }
                _ => Err(self.unsupported(&format!("method `{name}` on `AtomicInt`"), span)),
            },
            CType::Ext(ExtType::Channel(id)) => {
                let elem = self.elem_types.borrow().get(id).copied().unwrap_or(CType::Int);
                if elem != CType::Int {
                    return Err(self.unsupported(&format!("method `{name}` on a non-integer channel"), span));
                }
                let opt = self.option_type(CType::Int);
                match name {
                    "send" | "trySend" => {
                        let value = self.coerce_expr(&args[0].value, CType::Int)?;
                        Ok(format!("m_rt_ext_channel_i64_send({recv}, {value})"))
                    }
                    "recv" | "tryRecv" => {
                        let helper = self.add_helper(format!("static mopt_{opt} @H@(MRtIntChannel *channel) {{\n    int64_t value = 0;\n    if (m_rt_ext_channel_i64_recv(channel, &value)) return m_opt_{opt}_some(value);\n    return m_opt_{opt}_none();\n}}\n"));
                        Ok(format!("{helper}({recv})"))
                    }
                    "close" => Ok(format!("(m_rt_ext_channel_i64_close({recv}), 0)")),
                    "isClosed" => Ok(format!("m_rt_ext_channel_i64_is_closed({recv})")),
                    "isEmpty" => Ok(format!("m_rt_ext_channel_i64_is_empty({recv})")),
                    "len" => Ok(format!("m_rt_ext_channel_i64_len({recv})")),
                    _ => Err(self.unsupported(&format!("method `{name}` on `Channel`"), span)),
                }
            }
            CType::Ext(ExtType::Mutex(_)) => match name {
                "get" => Ok(format!("m_rt_ext_mutex_i64_get({recv})")),
                "set" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("(m_rt_ext_mutex_i64_set({recv}, {value}), 0)"))
                }
                "replace" => {
                    let value = self.coerce_expr(&args[0].value, CType::Int)?;
                    Ok(format!("m_rt_ext_mutex_i64_replace({recv}, {value})"))
                }
                "update" => {
                    let closure = self.closure_arg(&args[0], span)?;
                    Ok(format!("m_rt_ext_mutex_i64_update({recv}, {closure})"))
                }
                _ => Err(self.unsupported(&format!("method `{name}` on `Mutex`"), span)),
            },
            CType::Ext(ExtType::TaskQueue) => match name {
                "push" => {
                    let closure = self.closure_arg(&args[0], span)?;
                    Ok(format!("(m_rt_ext_task_queue_push({recv}, {closure}), 0)"))
                }
                "runNext" => Ok(format!("m_rt_ext_task_queue_run_next({recv})")),
                "runAll" => Ok(format!("m_rt_ext_task_queue_run_all({recv})")),
                "len" => Ok(format!("m_rt_ext_task_queue_len({recv})")),
                "isEmpty" => Ok(format!("m_rt_ext_task_queue_is_empty({recv})")),
                "clear" => Ok(format!("(m_rt_ext_task_queue_clear({recv}), 0)")),
                _ => Err(self.unsupported(&format!("method `{name}` on `TaskQueue`"), span)),
            },
            CType::Ext(ExtType::Image) => match name {
                "width" => Ok(format!("({recv})->width")),
                "height" => Ok(format!("({recv})->height")),
                "getPixel" | "pixelAt" => {
                    let x = self.coerce_expr(&args[0].value, CType::Int)?;
                    let y = self.coerce_expr(&args[1].value, CType::Int)?;
                    let opt = self.option_type(CType::IntList);
                    let helper = self.add_helper(format!("static mopt_{opt} @H@(MRtImage *image, int64_t x, int64_t y) {{\n    uint8_t pixel[4];\n    if (!m_rt_ext_image_get_pixel(image, x, y, pixel)) return m_opt_{opt}_none();\n    MIntList list; list.len = 4; list.items = (int64_t *)m_rt_data_alloc(4 * sizeof(int64_t));\n    for (int i = 0; i < 4; i++) list.items[i] = pixel[i];\n    return m_opt_{opt}_some(list);\n}}\n"));
                    Ok(format!("{helper}({recv}, {x}, {y})"))
                }
                "setPixel" => {
                    let mut codes = Vec::new();
                    for i in 0..6 {
                        codes.push(self.coerce_expr(&args[i].value, CType::Int)?);
                    }
                    let Some(me) = self.main_enums.get("MediaError").copied() else {
                        return Err(self.unsupported("the `MediaError` type", span));
                    };
                    let id = self.result_type(CType::Unit, self.enum_ctype(me));
                    let err = self.ext_error_value("MediaError", "InvalidInput", "m_text(\"invalid pixel\")");
                    let helper = self.add_res_helper(id, "MRtImage *image, int64_t x, int64_t y, int64_t r, int64_t g, int64_t b, int64_t a", &format!("    if (m_rt_ext_image_set_pixel(image, x, y, r, g, b, a)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({err});"));
                    Ok(format!("{helper}({recv}, {})", codes.join(", ")))
                }
                "fill" => {
                    let mut codes = Vec::new();
                    for i in 0..4 {
                        codes.push(self.coerce_expr(&args[i].value, CType::Int)?);
                    }
                    Ok(format!("(m_rt_ext_image_fill({recv}, (uint8_t)({}), (uint8_t)({}), (uint8_t)({}), (uint8_t)({})), 0)", codes[0], codes[1], codes[2], codes[3]))
                }
                "filled" => {
                    let mut codes = Vec::new();
                    for i in 0..4 {
                        codes.push(self.coerce_expr(&args[i].value, CType::Int)?);
                    }
                    Ok(format!("({{ MRtImage *copy = m_rt_ext_image_new_filled(({recv})->width, ({recv})->height, {}, {}, {}, {}, NULL, NULL); copy ? copy : {recv}; }})", codes[0], codes[1], codes[2], codes[3]))
                }
                "toRgba" | "pixels" => Ok(format!("m_rt_ext_image_to_rgba({recv})")),
                "toPpm" => Ok(format!("m_rt_ext_image_to_ppm({recv})")),
                "toBmp" => Ok(format!("m_rt_ext_image_to_bmp({recv})")),
                "toText" => Ok(format!("m_text(\"[image]\")")),
                _ => Err(self.unsupported(&format!("method `{name}` on `Image`"), span)),
            },
            CType::Ext(ExtType::Database) => {
                let Some(de) = self.main_enums.get("DbError").copied() else {
                    return Err(self.unsupported("the `DbError` type", span));
                };
                let err_ty = self.enum_ctype(de);
                let error_expr = self.ext_error_value("DbError", "InvalidInput", "error ? error : m_text(\"database failed\")");
                match name {
                    "createTable" | "dropTable" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let id = self.result_type(CType::Unit, err_ty);
                        let func = if name == "createTable" { "m_rt_ext_db_create_table" } else { "m_rt_ext_db_drop_table" };
                        let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name", &format!("    MStr *error = NULL;\n    if ({func}(db, name, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({error_expr});"));
                        Ok(format!("{helper}({recv}, {table})"))
                    }
                    "tables" => Ok(format!("m_rt_ext_db_tables({recv})")),
                    "insert" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let json = self.coerce_expr(&args[1].value, CType::Json)?;
                        let id = self.result_type(CType::Int, err_ty);
                        let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name, MJson *document", &format!("    int64_t result = 0; MStr *error = NULL;\n    if (m_rt_ext_db_insert(db, name, document, &result, &error)) return m_res_{id}_ok(result);\n    return m_res_{id}_err({error_expr});"));
                        Ok(format!("{helper}({recv}, {table}, {json})"))
                    }
                    "count" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let id = self.result_type(CType::Int, err_ty);
                        let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name", &format!("    int64_t count = 0; MStr *error = NULL;\n    if (m_rt_ext_db_count(db, name, &count, &error)) return m_res_{id}_ok(count);\n    return m_res_{id}_err({error_expr});"));
                        Ok(format!("{helper}({recv}, {table})"))
                    }
                    "all" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let list_ty = self.intern_list(CType::Json);
                        let (_, prefix, list_c, _) = self.list_info(list_ty).unwrap();
                        let id = self.result_type(list_ty, err_ty);
                        let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name", &format!("    MJson *value = NULL; MStr *error = NULL;\n    if (!m_rt_ext_db_all(db, name, &value, &error)) return m_res_{id}_err({error_expr});\n    MJsonList *items = m_rt_json_get_array_value(value);\n    {list_c} out = {prefix}_empty();\n    if (items && items->items) for (size_t i = 0; i < items->len; i++) {prefix}_push(&out, items->items[i]);\n    return m_res_{id}_ok(out);"));
                        Ok(format!("{helper}({recv}, {table})"))
                    }
                    "ids" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let id = self.result_type(CType::IntList, err_ty);
                        let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name", &format!("    MIntList out = {{0}}; MStr *error = NULL;\n    if (m_rt_ext_db_ids(db, name, &out, &error)) return m_res_{id}_ok(out);\n    return m_res_{id}_err({error_expr});"));
                        Ok(format!("{helper}({recv}, {table})"))
                    }
                    "get" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let row_id = self.coerce_expr(&args[1].value, CType::Int)?;
                        let opt = self.option_type(CType::Json);
                        let rid = self.result_type(CType::Option(opt), err_ty);
                        let helper = self.add_res_helper(rid, "MRtDatabase *db, MStr *name, int64_t id", &format!("    MJson *out = NULL; MStr *error = NULL;\n    if (!m_rt_ext_db_get(db, name, id, &out, &error)) return m_res_{rid}_err({error_expr});\n    if (out) return m_res_{rid}_ok(m_opt_{opt}_some(out));\n    return m_res_{rid}_ok(m_opt_{opt}_none());"));
                        Ok(format!("{helper}({recv}, {table}, {row_id})"))
                    }
                    "update" | "delete" => {
                        let table = self.coerce_expr(&args[0].value, CType::Text)?;
                        let id_val = self.coerce_expr(&args[1].value, CType::Int)?;
                        let id = self.result_type(CType::Bool, err_ty);
                        if name == "update" {
                            let json = self.coerce_expr(&args[2].value, CType::Json)?;
                            let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name, int64_t row, MJson *document", &format!("    bool changed = false; MStr *error = NULL;\n    if (m_rt_ext_db_update(db, name, row, document, &changed, &error)) return m_res_{id}_ok(changed);\n    return m_res_{id}_err({error_expr});"));
                            Ok(format!("{helper}({recv}, {table}, {id_val}, {json})"))
                        } else {
                            let helper = self.add_res_helper(id, "MRtDatabase *db, MStr *name, int64_t row", &format!("    bool changed = false; MStr *error = NULL;\n    if (m_rt_ext_db_delete(db, name, row, &changed, &error)) return m_res_{id}_ok(changed);\n    return m_res_{id}_err({error_expr});"));
                            Ok(format!("{helper}({recv}, {table}, {id_val})"))
                        }
                    }
                    "toJson" => Ok(format!("m_rt_ext_db_to_json({recv})")),
                    "close" => Ok("0".into()),
                    "path" => Ok(format!("({recv})->path ? ({recv})->path : m_text(\"\")")),
                    "save" => {
                        let id = self.result_type(CType::Unit, err_ty);
                        let helper = self.add_res_helper(id, "MRtDatabase *db", &format!("    MStr *error = NULL;\n    if (m_rt_ext_db_save(db, &error)) return m_res_{id}_ok(0);\n    return m_res_{id}_err({error_expr});"));
                        Ok(format!("{helper}({recv})"))
                    }
                    _ => Err(self.unsupported(&format!("method `{name}` on `Database`"), span)),
                }
            }
            _ => Err(self.unsupported(&format!("method `{name}` on this extended standard-library value"), span)),
        }
    }
}
