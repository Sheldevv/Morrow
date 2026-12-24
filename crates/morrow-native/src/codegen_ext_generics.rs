fn substitute_self_with_target(ty: &TypeExpr, target: &TypeExpr) -> TypeExpr {
    match &ty.kind {
        TypeKind::Path { path, args } if path.len() == 1 && path[0] == "Self" => target.clone(),
        TypeKind::Path { path, args } => TypeExpr {
            kind: TypeKind::Path {
                path: path.clone(),
                args: args.iter().map(|arg| substitute_self_with_target(arg, target)).collect(),
            },
            span: ty.span,
        },
        TypeKind::Option(inner) => TypeExpr {
            kind: TypeKind::Option(Box::new(substitute_self_with_target(inner, target))),
            span: ty.span,
        },
        TypeKind::Array(inner, size) => TypeExpr {
            kind: TypeKind::Array(Box::new(substitute_self_with_target(inner, target)), *size),
            span: ty.span,
        },
        TypeKind::Map(key, value) => TypeExpr {
            kind: TypeKind::Map(
                Box::new(substitute_self_with_target(key, target)),
                Box::new(substitute_self_with_target(value, target)),
            ),
            span: ty.span,
        },
        TypeKind::Tuple(items) => TypeExpr {
            kind: TypeKind::Tuple(items.iter().map(|item| substitute_self_with_target(item, target)).collect()),
            span: ty.span,
        },
        TypeKind::Function { params, ret, throws } => TypeExpr {
            kind: TypeKind::Function {
                params: params.iter().map(|param| substitute_self_with_target(param, target)).collect(),
                ret: Box::new(substitute_self_with_target(ret, target)),
                throws: throws.clone(),
            },
            span: ty.span,
        },
        TypeKind::Read(inner) => TypeExpr {
            kind: TypeKind::Read(Box::new(substitute_self_with_target(inner, target))),
            span: ty.span,
        },
        TypeKind::Write(inner) => TypeExpr {
            kind: TypeKind::Write(Box::new(substitute_self_with_target(inner, target))),
            span: ty.span,
        },
        _ => ty.clone(),
    }
}

impl<'a> Codegen<'a> {
    fn resolve_type_subst(
        &self,
        module: Option<usize>,
        ty: &TypeExpr,
        subst: &HashMap<String, CType>,
    ) -> Cg<CType> {
        if let TypeKind::Path { path, args } = &ty.kind {
            if args.is_empty() && path.len() == 1 {
                if let Some(concrete) = subst.get(&path[0]) {
                    return Ok(*concrete);
                }
            }
        }
        match &ty.kind {
            TypeKind::Option(inner) => {
                let inner = self.resolve_type_subst(module, inner, subst)?;
                Ok(CType::Option(self.option_type(inner)))
            }
            TypeKind::Array(inner, _) => {
                let element = self.resolve_type_subst(module, inner, subst)?;
                Ok(self.intern_list(element))
            }
            TypeKind::Map(key, value) => {
                let key = self.resolve_type_subst(module, key, subst)?;
                let value = self.resolve_type_subst(module, value, subst)?;
                Ok(CType::Map(self.intern_map(key, value)))
            }
            TypeKind::Tuple(items) => {
                let mut concrete = Vec::new();
                for item in items {
                    concrete.push(self.resolve_type_subst(module, item, subst)?);
                }
                if let Some(index) = self.find_tuple_struct(&concrete) {
                    Ok(CType::Struct(index))
                } else {
                    Err(self.unsupported("this tuple type in the native backend", ty.span))
                }
            }
            TypeKind::Function { params, ret, throws } => {
                if !throws.is_empty() {
                    return Err(self.unsupported("throwing function types in the native backend", ty.span));
                }
                let mut resolved = Vec::new();
                for param in params {
                    resolved.push(self.resolve_type_subst(module, param, subst)?);
                }
                let ret = self.resolve_type_subst(module, ret, subst)?;
                Ok(CType::Function(self.intern_fn_type(resolved, ret)))
            }
            TypeKind::Read(inner) | TypeKind::Write(inner) => {
                self.resolve_type_subst(module, inner, subst)
            }
            TypeKind::Path { path, args } if args.len() == 1 && path.last().is_some_and(|name| name == "List") => {
                let element = self.resolve_type_subst(module, &args[0], subst)?;
                Ok(self.intern_list(element))
            }
            TypeKind::Path { path, args } if args.len() == 2 && path.last().is_some_and(|name| name == "Map") => {
                let key = self.resolve_type_subst(module, &args[0], subst)?;
                let value = self.resolve_type_subst(module, &args[1], subst)?;
                Ok(CType::Map(self.intern_map(key, value)))
            }
            TypeKind::Path { path, args } if args.len() == 1 && path.last().is_some_and(|name| matches!(name.as_str(), "Set" | "Queue" | "Stack" | "Deque" | "Iterator")) => {
                let inner = self.resolve_type_subst(module, &args[0], subst)?;
                Ok(match path.last().map(String::as_str) {
                    Some("Set") => CType::Set(self.intern_elem(inner)),
                    Some("Queue") => CType::Queue(self.intern_elem(inner)),
                    Some("Stack") => CType::Stack(self.intern_elem(inner)),
                    Some("Deque") => CType::Deque(self.intern_elem(inner)),
                    _ => CType::Iterator(self.intern_elem(inner)),
                })
            }
            TypeKind::Path { path, args } if args.len() == 2 && path.last().is_some_and(|name| name == "Result") => {
                let ok = self.resolve_type_subst(module, &args[0], subst)?;
                let err = self.resolve_type_subst(module, &args[1], subst)?;
                Ok(CType::Result(self.result_type(ok, err)))
            }
            _ => self.resolve_type_in(module, ty),
        }
    }

    fn collect_late_aliases(&mut self, program: &Program, _module: Option<usize>) -> Cg<()> {
        for item in &program.items {
            let ItemKind::Struct(decl) = &item.kind else { continue; };
            if !decl.generics.is_empty() { continue; }
            if let StructKind::Alias(inner) | StructKind::Distinct(inner) = &decl.kind {
                if let Ok(ty) = self.resolve_type_in(None, inner) {
                    self.aliases.insert(decl.name.clone(), ty);
                }
            }
        }
        Ok(())
    }

    fn generic_instance_key(&self, name: &str, concrete: &[CType]) -> String {
        let mut key = name.to_string();
        key.push('#');
        for ty in concrete {
            key.push_str(&self.c_type_name(*ty));
            key.push(',');
        }
        key
    }

    fn register_generic_instance(&mut self, name: &str, concrete: Vec<CType>) -> Cg<usize> {
        let key = self.generic_instance_key(name, &concrete);
        if let Some(index) = self.generic_struct_instances.get(&key) {
            return Ok(*index);
        }
        let Some((decl, module)) = self.generic_structs.get(name).cloned() else {
            return Err(self.unsupported(&format!("the generic type `{name}`"), Span::new(0, 0)));
        };
        if concrete.len() != decl.generics.len() {
            return Err(self.unsupported(&format!("the generic type `{name}` arguments"), decl.name_span));
        }
        let subst: HashMap<String, CType> = decl.generics.iter().cloned().zip(concrete).collect();
        let index = self.structs.len();
        let c_name = format!("mgenst_{}_{}", sanitize(name), index);
        self.structs.push(StructDef {
            name: decl.name.clone(),
            c_name,
            fields: Vec::new(),
            defaults: HashMap::new(),
            valid: false,
            tuple_like: false,
            constructors: decl.constructors.clone(),
            init: decl.init.clone(),
            auto_params: decl.auto_params.clone(),
        });
        self.generic_struct_instances.insert(key, index);
        self.generic_struct_substs.insert(index, subst.clone());
        let saved = std::mem::replace(&mut self.type_subst, subst);
        let mut fields = Vec::new();
        let mut defaults = HashMap::new();
        let mut error = None;
        for field in &decl.fields {
            match self.resolve_type_in(module, &field.ty) {
                Ok(ty) if ty != CType::Unit => {
                    fields.push((field.name.clone(), ty));
                    if let Some(default) = &field.default {
                        defaults.insert(field.name.clone(), default.clone());
                    }
                }
                Ok(_) => { error = Some(self.unsupported("a `Unit` field", field.name_span)); break; }
                Err(diagnostic) => { error = Some(diagnostic); break; }
            }
        }
        self.type_subst = saved;
        if let Some(diagnostic) = error {
            return Err(diagnostic);
        }
        self.structs[index].fields = fields;
        self.structs[index].defaults = defaults;
        self.structs[index].valid = true;
        Ok(index)
    }

    fn specialize_generic_structs(&mut self) -> Cg<()> {
        if self.generic_structs.is_empty() {
            return Ok(());
        }
        fn scan(this: &Codegen<'_>, ty: &Ty, wanted: &mut Vec<(String, Vec<Ty>)>) {
            match ty {
                Ty::Generic(name, args) => {
                    if this.generic_structs.contains_key(name) {
                        wanted.push((name.clone(), args.clone()));
                    }
                    for arg in args { scan(this, arg, wanted); }
                }
                Ty::List(inner) | Ty::Set(inner) | Ty::Queue(inner) | Ty::Stack(inner)
                | Ty::Deque(inner) | Ty::Option(inner) | Ty::Iterator(inner)
                | Ty::Array(inner, _) | Ty::Slice(inner) => scan(this, inner, wanted),
                Ty::Map(key, value) => { scan(this, key, wanted); scan(this, value, wanted); }
                Ty::Result(ok, _) => scan(this, ok, wanted),
                Ty::Function(params, ret, _) => {
                    for param in params { scan(this, param, wanted); }
                    scan(this, ret, wanted);
                }
                Ty::Record(fields) => {
                    for (_, field) in fields { scan(this, field, wanted); }
                }
                Ty::Tuple(items) => { for item in items { scan(this, item, wanted); } }
                _ => {}
            }
        }
        let span = Span::new(0, 0);
        loop {
            let mut wanted = Vec::new();
            let types: Vec<Ty> = self.types.values().cloned().collect();
            for ty in &types {
                scan(self, ty, &mut wanted);
            }
            let mut added = false;
            for (name, args) in wanted {
                let mut concrete = Vec::new();
                let mut ok = true;
                for arg in &args {
                    match self.c_type_from_ty(arg, span) {
                        Ok(ty) => concrete.push(ty),
                        Err(_) => { ok = false; break; }
                    }
                }
                if !ok { continue; }
                let key = self.generic_instance_key(&name, &concrete);
                if !self.generic_struct_instances.contains_key(&key) {
                    self.register_generic_instance(&name, concrete)?;
                    added = true;
                }
            }
            if !added { break; }
        }
        Ok(())
    }

    fn call_generic_struct_constructor(
        &mut self,
        name: &str,
        explicit: &[TypeExpr],
        args: &[Arg],
        expr: &Expr,
    ) -> Cg<String> {
        let Some((decl, module)) = self.generic_structs.get(name).cloned() else {
            return Err(self.unsupported(&format!("the generic type `{name}`"), expr.span));
        };
        let mut subst = HashMap::new();
        if !explicit.is_empty() {
            if explicit.len() != decl.generics.len() {
                return Err(self.unsupported("this generic argument count", expr.span));
            }
            for (generic, ty) in decl.generics.iter().zip(explicit) {
                subst.insert(generic.clone(), self.resolve_type_in(module, ty)?);
            }
        }
        if subst.len() != decl.generics.len() {
            let params: Vec<Param> = if let Some(constructor) = decl.constructors.first() {
                constructor.params.clone()
            } else {
                decl.auto_params.clone()
            };
            for (position, param) in params.iter().enumerate() {
                let Some(arg) = args.get(position) else { break; };
                if let Some(actual) = self.expr_type_robust(&arg.value).or_else(|| self.ty(&arg.value).ok()) {
                    self.unify_type_expr(module, &param.ty, actual, &decl.generics, &mut subst);
                }
            }
        }
        if subst.len() != decl.generics.len() {
            if let Some(Ty::Generic(table_name, table_args)) = self.types.get(&expr.span.start) {
                if table_name == name && table_args.len() == decl.generics.len() {
                    let mut concrete = Vec::new();
                    let mut ok = true;
                    for arg in table_args {
                        match self.c_type_from_ty(arg, expr.span) {
                            Ok(ty) => concrete.push(ty),
                            Err(_) => { ok = false; break; }
                        }
                    }
                    if ok {
                        for (generic, ty) in decl.generics.iter().zip(concrete) {
                            subst.entry(generic.clone()).or_insert(ty);
                        }
                    }
                }
            }
        }
        let mut concrete = Vec::new();
        for generic in &decl.generics {
            let Some(ty) = subst.get(generic) else {
                return Err(self.unsupported(
                    &format!("inference of the generic parameter `{generic}` for `{name}`"),
                    expr.span,
                ));
            };
            concrete.push(*ty);
        }
        let index = self.register_generic_instance(name, concrete)?;
        self.class_construct(index, args, expr.span)
    }

    fn class_construct(&mut self, index: usize, args: &[Arg], span: Span) -> Cg<String> {
        let ty = CType::Struct(index);
        let c_ty = self.c_type_name(ty);
        let subst = self.generic_struct_substs.get(&index).cloned().unwrap_or_default();
        let saved = std::mem::replace(&mut self.type_subst, subst);
        let result = (|| -> Cg<String> {
            let constructor = self.structs[index].constructors.first().cloned();
            let auto_params = self.structs[index].auto_params.clone();
            let fields = self.structs[index].fields.clone();
            let init = self.structs[index].init.clone();
            let param_defs: Vec<Param> = if let Some(constructor) = &constructor {
                constructor.params.clone()
            } else {
                auto_params.clone()
            };
            let mut param_types = Vec::new();
            let mut param_names = Vec::new();
            let mut defaults = Vec::new();
            let mut variadic = false;
            if constructor.is_some() || !auto_params.is_empty() {
                for param in &param_defs {
                    let ty = self.resolve_type_in(None, &param.ty)?;
                    if param.variadic {
                        param_types.push(self.intern_list(ty));
                        param_names.push(param.name.clone());
                        defaults.push(None);
                        variadic = true;
                    } else {
                        param_types.push(ty);
                        param_names.push(param.name.clone());
                        defaults.push(param.default.clone());
                    }
                }
            } else {
                let field_defaults = self.structs[index].defaults.clone();
                for (field_name, field_ty) in &fields {
                    param_types.push(*field_ty);
                    param_names.push(field_name.clone());
                    defaults.push(field_defaults.get(field_name).cloned());
                }
            }
            let values = self.prepare_call_args(
                &self.structs[index].name.clone(),
                &param_types,
                &defaults,
                variadic,
                &param_names,
                args,
                span,
            )?;
            let init_code = self.default_code(ty)?;
            let temp = self.bind("obj", ty);
            self.line(&format!("{c_ty} {temp} = {init_code};"));
            if let Some(constructor) = constructor {
                self.scopes.push(HashMap::new());
                self.defers.push(Vec::new());
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert("self".into(), Local { c_name: temp.clone(), ty });
                }
                for ((param, value), param_ty) in param_defs.iter().zip(values).zip(&param_types) {
                    let local = self.bind(&param.name, *param_ty);
                    self.line(&format!("{} {local} = {value};", self.c_type_name(*param_ty)));
                }
                let body = match &constructor.body {
                    FnBody::Block(block) => self.emit_block_contents(block, CType::Unit),
                    FnBody::Expr(expr) => self.expr_statement(expr, CType::Unit),
                };
                if body.is_ok() {
                    let _ = self.emit_current_defers();
                }
                self.defers.pop();
                self.scopes.pop();
                body?;
            } else {
                if !auto_params.is_empty() {
                    for ((param, value), param_ty) in auto_params.iter().zip(values).zip(&param_types) {
                        let _ = param_ty;
                        self.line(&format!("({temp}).{} = {value};", c_field_name(&param.name)));
                    }
                } else {
                    for ((field_name, _), value) in fields.iter().zip(values) {
                        self.line(&format!("({temp}).{} = {value};", c_field_name(field_name)));
                    }
                }
                if let Some(block) = init {
                    self.scopes.push(HashMap::new());
                    self.defers.push(Vec::new());
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.insert("self".into(), Local { c_name: temp.clone(), ty });
                    }
                    let result = self.emit_block_contents(&block, CType::Unit);
                    if result.is_ok() {
                        let _ = self.emit_current_defers();
                    }
                    self.defers.pop();
                    self.scopes.pop();
                    result?;
                }
            }
            Ok(temp)
        })();
        self.type_subst = saved;
        result
    }

    fn unify_type_expr(
        &self,
        module: Option<usize>,
        ty: &TypeExpr,
        concrete: CType,
        generics: &[String],
        subst: &mut HashMap<String, CType>,
    ) {
        match &ty.kind {
            TypeKind::Read(inner) | TypeKind::Write(inner) => {
                self.unify_type_expr(module, inner, concrete, generics, subst);
            }
            TypeKind::Path { path, args } if args.is_empty() => {
                if path.len() == 1 && generics.contains(&path[0]) {
                    subst.entry(path[0].clone()).or_insert(concrete);
                    return;
                }
                match path.last().map(String::as_str) {
                    Some("Int") | Some("Integer") | Some("Char") => {}
                    Some("Float") | Some("Double") => {}
                    Some("Bool") | Some("Boolean") => {}
                    Some("Text") | Some("String") => {}
                    Some("Number") => {}
                    _ => {}
                }
            }
            TypeKind::Option(inner) => {
                if let CType::Option(id) = concrete {
                    let inner_ty = self.option_types.borrow()[id];
                    self.unify_type_expr(module, inner, inner_ty, generics, subst);
                }
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Option") && args.len() == 1 =>
            {
                if let CType::Option(id) = concrete {
                    let inner_ty = self.option_types.borrow()[id];
                    self.unify_type_expr(module, &args[0], inner_ty, generics, subst);
                }
            }
            TypeKind::Array(inner, _) => {
                if let Some((element, _, _, _)) = self.list_info(concrete) {
                    self.unify_type_expr(module, inner, element, generics, subst);
                }
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "List") && args.len() == 1 =>
            {
                if let Some((element, _, _, _)) = self.list_info(concrete) {
                    self.unify_type_expr(module, &args[0], element, generics, subst);
                }
            }
            TypeKind::Path { path, args }
                if path.last().is_some_and(|name| name == "Map") && args.len() == 2 =>
            {
                if let CType::Map(id) = concrete {
                    let (key, value) = self.map_types.borrow()[id];
                    self.unify_type_expr(module, &args[0], key, generics, subst);
                    self.unify_type_expr(module, &args[1], value, generics, subst);
                }
            }
            TypeKind::Map(key_ty, value_ty) => {
                if let CType::Map(id) = concrete {
                    let (key, value) = self.map_types.borrow()[id];
                    self.unify_type_expr(module, key_ty, key, generics, subst);
                    self.unify_type_expr(module, value_ty, value, generics, subst);
                }
            }
            TypeKind::Path { path, args }
                if args.len() == 1
                    && path.last().is_some_and(|name| {
                        matches!(name.as_str(), "Set" | "Queue" | "Stack" | "Deque" | "Iterator")
                    }) =>
            {
                let inner = match concrete {
                    CType::Set(id) | CType::Queue(id) | CType::Stack(id) | CType::Deque(id)
                    | CType::Iterator(id) => Some(self.elem_types.borrow()[id]),
                    _ => None,
                };
                if let Some(inner) = inner {
                    self.unify_type_expr(module, &args[0], inner, generics, subst);
                }
            }
            TypeKind::Tuple(elements) => {
                if let CType::Struct(index) = concrete {
                    if self.structs[index].tuple_like {
                        let fields = self.structs[index].fields.clone();
                        if fields.len() == elements.len() {
                            for (element, (_, field_ty)) in elements.iter().zip(fields) {
                                self.unify_type_expr(module, element, field_ty, generics, subst);
                            }
                        }
                    }
                }
            }
            TypeKind::Function { params, ret, .. } => {
                if let CType::Function(id) = concrete {
                    let signature = self.fn_type(id);
                    if signature.params.len() == params.len() {
                        for (param_ty, concrete_param) in params.iter().zip(signature.params) {
                            self.unify_type_expr(module, param_ty, concrete_param, generics, subst);
                        }
                        self.unify_type_expr(module, ret, signature.ret, generics, subst);
                    }
                }
            }
            _ => {}
        }
    }

    fn infer_generic_subst(
        &self,
        module: Option<usize>,
        decl: &FnDecl,
        explicit: &[TypeExpr],
        args: &[Arg],
        expected: Option<CType>,
    ) -> Cg<HashMap<String, CType>> {
        let mut subst = HashMap::new();
        if !explicit.is_empty() {
            if explicit.len() != decl.generics.len() {
                return Err(self.unsupported("this generic argument count", decl.span));
            }
            for (name, ty) in decl.generics.iter().zip(explicit) {
                let concrete = self.resolve_type_in(module, ty)?;
                subst.insert(name.clone(), concrete);
            }
        }
        let mut param_index = 0usize;
        for (position, param) in decl.params.iter().enumerate() {
            if position == 0 && param.name == "self" {
                continue;
            }
            let arg = args.get(param_index);
            if let Some(arg) = arg {
                if arg.name.is_some() {
                    param_index += 1;
                    continue;
                }
                if let Some(actual) = self
                    .expr_type_robust(&arg.value)
                    .or_else(|| self.ty(&arg.value).ok())
                {
                    if param.variadic {
                        if matches!(arg.value.kind, ExprKind::Spread(_)) {
                            self.unify_type_expr(module, &param.ty, actual, &decl.generics, &mut subst);
                        } else if let Some((element, _, _, _)) = self.list_info(actual) {
                            self.unify_type_expr(module, &param.ty, element, &decl.generics, &mut subst);
                        } else {
                            self.unify_type_expr(module, &param.ty, actual, &decl.generics, &mut subst);
                        }
                    } else {
                        self.unify_type_expr(module, &param.ty, actual, &decl.generics, &mut subst);
                    }
                }
            }
            param_index += 1;
        }
        if let Some(expected) = expected {
            if let Some(ret) = &decl.ret {
                self.unify_type_expr(module, ret, expected, &decl.generics, &mut subst);
            }
        }
        Ok(subst)
    }

    fn call_generic_function(
        &mut self,
        decl: &FnDecl,
        module: Option<usize>,
        explicit: &[TypeExpr],
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let expected = self
            .types
            .get(&span.start)
            .and_then(|ty| self.c_type_from_ty(ty, span).ok());
        let subst = self.infer_generic_subst(module, decl, explicit, args, expected)?;
        for generic in &decl.generics {
            if !subst.contains_key(generic) {
                return Err(self.unsupported(
                    &format!("inference of the generic parameter `{generic}`"),
                    span,
                ));
            }
        }
        let saved_subst = std::mem::replace(&mut self.type_subst, subst.clone());
        let saved_module = self.current_module;
        if module.is_some() {
            self.current_module = module;
        }
        let result = (|| -> Cg<(String, String)> {
            let mut signature = self.signature_for(decl, module)?;
            let mut key = format!("{}:", decl.name);
            for generic in &decl.generics {
                key.push_str(&self.c_type_name(subst[generic]));
                key.push(',');
            }
            key.push('#');
            for param in &signature.params {
                key.push_str(&self.c_type_name(*param));
                key.push(',');
            }
            key.push_str(&self.c_type_name(signature.ret));
            if let Some(name) = self.generic_fn_cache.get(&key).cloned() {
                let prepared = self.prepare_call_args(
                    &decl.name,
                    &signature.params,
                    &signature.defaults,
                    signature.variadic,
                    &signature.param_names,
                    args,
                    span,
                )?;
                return Ok((format!("{}({})", name, prepared.join(", ")), key));
            }
            self.generic_counter += 1;
            let helper_name = format!("mgen_{}_{}", sanitize(&decl.name), self.generic_counter);
            self.generic_fn_cache.insert(key.clone(), helper_name.clone());
            signature.c_name = helper_name.clone();
            let body = self.compile_function(decl, &signature)?;
            self.helpers.push(body);
            let prepared = self.prepare_call_args(
                &decl.name,
                &signature.params,
                &signature.defaults,
                signature.variadic,
                &signature.param_names,
                args,
                span,
            )?;
            Ok((format!("{}({})", helper_name, prepared.join(", ")), key))
        })();
        self.type_subst = saved_subst;
        self.current_module = saved_module;
        result.map(|(code, _)| code)
    }

    fn call_generic_method(
        &mut self,
        receiver: &Expr,
        receiver_ty: CType,
        decl: &FnDecl,
        module: Option<usize>,
        explicit: &[TypeExpr],
        args: &[Arg],
        span: Span,
    ) -> Cg<String> {
        let expected = self
            .types
            .get(&span.start)
            .and_then(|ty| self.c_type_from_ty(ty, span).ok());
        let subst = self.infer_generic_subst(module, decl, explicit, args, expected)?;
        for generic in &decl.generics {
            if !subst.contains_key(generic) {
                return Err(self.unsupported(
                    &format!("inference of the generic parameter `{generic}`"),
                    span,
                ));
            }
        }
        let saved_subst = std::mem::replace(&mut self.type_subst, subst.clone());
        let saved_module = self.current_module;
        if module.is_some() {
            self.current_module = module;
        }
        let result = (|| -> Cg<String> {
            let mut params = Vec::new();
            let mut param_names = Vec::new();
            let mut defaults = Vec::new();
            let mut variadic = false;
            let mut mut_self = false;
            for (param_index, param) in decl.params.iter().enumerate() {
                if param_index == 0 && param.name == "self" {
                    mut_self = param.mode == ParamMode::Write;
                    params.push(receiver_ty);
                    param_names.push(param.name.clone());
                    defaults.push(None);
                    continue;
                }
                if param.mode == ParamMode::Write {
                    return Err(self.unsupported("`mut` parameters in the native backend", param.ty.span));
                }
                let ty = self.resolve_type_in(module, &param.ty)?;
                if param.variadic {
                    params.push(self.intern_list(ty));
                    param_names.push(param.name.clone());
                    defaults.push(None);
                    variadic = true;
                    continue;
                }
                if ty == CType::Unit {
                    return Err(self.unsupported("`Unit` parameters", param.ty.span));
                }
                params.push(ty);
                param_names.push(param.name.clone());
                defaults.push(param.default.clone());
            }
            let ret = match &decl.ret {
                Some(ty) => self.resolve_type_in(module, ty)?,
                None => CType::Unit,
            };
            let throws = match decl.throws.first() {
                Some(ty) => Some(self.resolve_type_in(module, ty)?),
                None => None,
            };
            let mut key = format!("{}:{}", decl.name, self.c_type_name(receiver_ty));
            for generic in &decl.generics {
                key.push_str(&self.c_type_name(subst[generic]));
                key.push(',');
            }
            key.push('#');
            for param in &params {
                key.push_str(&self.c_type_name(*param));
                key.push(',');
            }
            key.push_str(&self.c_type_name(ret));
            if let Some(name) = self.generic_fn_cache.get(&key).cloned() {
                let signature = {
                    let mut values = vec![self.expr(receiver)?];
                    let prepared = self.prepare_call_args(
                        &decl.name,
                        &params[1..],
                        &defaults[1..],
                        variadic,
                        &param_names[1..],
                        args,
                        span,
                    )?;
                    values.extend(prepared);
                    (name, values)
                };
                return Ok(format!("{}({})", signature.0, signature.1.join(", ")));
            }
            self.generic_counter += 1;
            let helper_name = format!("mgenm_{}_{}", sanitize(&decl.name), self.generic_counter);
            self.generic_fn_cache.insert(key, helper_name.clone());
            let signature = FnSig {
                params: params.clone(),
                ret,
                c_name: helper_name.clone(),
                mut_self,
                throws,
                param_names: param_names.clone(),
                defaults: defaults.clone(),
                variadic,
            };
            let body = self.compile_function(decl, &signature)?;
            self.helpers.push(body);
            let mut values = Vec::new();
            if mut_self {
                let (place, _) = self.lvalue_code(receiver)?;
                values.push(format!("&({place})"));
            } else {
                values.push(self.expr(receiver)?);
            }
            let prepared = self.prepare_call_args(
                &decl.name,
                &params[1..],
                &defaults[1..],
                variadic,
                &param_names[1..],
                args,
                span,
            )?;
            values.extend(prepared);
            Ok(format!("{}({})", helper_name, values.join(", ")))
        })();
        self.type_subst = saved_subst;
        self.current_module = saved_module;
        result
    }
}
