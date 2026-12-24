//! Checker support for the extended standard library modules.
//!
//! These functions give type signatures to the namespaces and methods that the
//! interpreter implements in `stdlib_ext.rs`: cryptography, cooperative
//! concurrency, networking, reflection, debugging, testing, benchmarking,
//! databases, media, GUI, and the new I/O, filesystem, time, data and system
//! APIs.

use super::*;

impl<'a> Checker<'a> {
    pub(super) fn ext_check_args(
        &mut self,
        label: &str,
        args: &[Arg],
        min: usize,
        types: &[Option<Ty>],
        span: Span,
    ) {
        let max = types.len();
        if args.len() < min || args.len() > max {
            let expected = if min == max {
                format!("{min}")
            } else if min == 0 {
                format!("at most {max}")
            } else {
                format!("{min} to {max}")
            };
            self.error(
                "T031",
                format!(
                    "`{label}` takes {expected} argument(s), found {}",
                    args.len()
                ),
                span,
            );
        }
        for (index, arg) in args.iter().enumerate() {
            let expected = types.get(index).and_then(|ty| ty.clone());
            let actual = self.check_expr(&arg.value, expected.as_ref());
            if let Some(expected) = expected {
                self.expect(&actual, &expected, arg.value.span);
            }
        }
    }

    fn ext_result(&self, inner: Ty, error: &str) -> Ty {
        Ty::result(inner, BTreeSet::from([error.to_string()]))
    }

    pub(super) fn check_ext_namespace(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        self.check_ext_namespace_core(namespace, name, args, span)
            .or_else(|| self.check_ext_namespace_sys(namespace, name, args, span))
            .or_else(|| self.check_ext_namespace_data(namespace, name, args, span))
            .or_else(|| self.check_ext_namespace_db_media_gui(namespace, name, args, span))
    }

    /// `std.crypto`, `std.concurrent`, `std.net`, `std.reflect`, `std.debug`,
    /// `std.test` and `std.bench`.
    fn check_ext_namespace_core(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let label = format!("std.{namespace}.{name}");
        match namespace {
            "crypto" => match name {
                "sha1" | "sha256" | "sha512" | "hexEncode" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Text)
                }
                "sha1Bytes" | "sha256Bytes" | "sha512Bytes" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bytes)], span);
                    Some(Ty::Text)
                }
                "hmacSha256" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(Ty::Text)
                }
                "hmacSha256Bytes" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Bytes), Some(Ty::Bytes)], span);
                    Some(Ty::Text)
                }
                "crc32" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bytes)], span);
                    Some(Ty::Int)
                }
                "crc32Text" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Int)
                }
                "randomBytes" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                    Some(self.ext_result(Ty::Bytes, "IOError"))
                }
                "hexDecode" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(self.ext_result(Ty::Bytes, "ParseError"))
                }
                "constantTimeEquals" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(Ty::Bool)
                }
                "constantTimeEqualsBytes" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Bytes), Some(Ty::Bytes)], span);
                    Some(Ty::Bool)
                }
                _ => None,
            },
            "concurrent" => match name {
                "atomic" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                    Some(Ty::AtomicInt)
                }
                "taskQueue" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::TaskQueue)
                }
                "workerCount" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "yield" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Unit)
                }
                "parallelFor" => {
                    self.require_arity(&label, args, 3, span);
                    if let Some(arg) = args.get(0) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                        self.expect(&ty, &Ty::Int, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                        self.expect(&ty, &Ty::Int, arg.value.span);
                    }
                    if let Some(arg) = args.get(2) {
                        self.check_callback(&label, arg, &[Ty::Int], &Ty::Unit);
                    }
                    Some(Ty::Unit)
                }
                "parallelMap" => {
                    self.require_arity(&label, args, 2, span);
                    let element = self.check_list_argument(&label, args, 0);
                    let mapped = match args.get(1) {
                        Some(arg) => {
                            self.check_callback(&label, arg, &[element.clone()], &Ty::Unknown)
                        }
                        None => Ty::Unknown,
                    };
                    Some(Ty::list(mapped))
                }
                "channel" | "mutex" => {
                    // Non-generic calls infer the value type from context or
                    // arguments; explicit type arguments use the generic path.
                    let inner = if name == "channel" {
                        match args.first() {
                            Some(arg) => self.check_expr(&arg.value, None),
                            None => Ty::Unknown,
                        }
                    } else {
                        match args.first() {
                            Some(arg) => self.check_expr(&arg.value, None),
                            None => Ty::Unknown,
                        }
                    };
                    if name == "channel" && !args.is_empty() {
                        self.error(
                            "T031",
                            "`std.concurrent.channel<T>()` takes no arguments",
                            span,
                        );
                    }
                    let kind = if name == "channel" {
                        Ty::Channel(Box::new(inner))
                    } else {
                        Ty::Mutex(Box::new(inner))
                    };
                    Some(kind)
                }
                _ => None,
            },
            "net" => {
                let net = |inner: Ty| Ty::result(inner, BTreeSet::from(["NetError".to_string()]));
                self.require_impure(&label, span);
                match name {
                    "tcpConnect" => {
                        self.ext_check_args(
                            &label,
                            args,
                            2,
                            &[Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(net(Ty::TcpStream))
                    }
                    "tcpListen" => {
                        self.ext_check_args(
                            &label,
                            args,
                            2,
                            &[Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(net(Ty::TcpListener))
                    }
                    "udpBind" => {
                        self.ext_check_args(
                            &label,
                            args,
                            2,
                            &[Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(net(Ty::UdpSocket))
                    }
                    "resolve" => {
                        self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                        Some(net(Ty::list(Ty::Text)))
                    }
                    "isSupported" => {
                        self.ext_check_args(&label, args, 0, &[], span);
                        Some(Ty::Bool)
                    }
                    _ => None,
                }
            }
            "reflect" => match name {
                "typeName" | "valueKind" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(Ty::Text)
                }
                "fields" | "methodNames" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(Ty::list(Ty::Text))
                }
                "fieldCount" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(Ty::Int)
                }
                "getField" => {
                    self.ext_check_args(&label, args, 2, &[None, Some(Ty::Text)], span);
                    Some(Ty::option(Ty::Json))
                }
                "hasField" => {
                    self.ext_check_args(&label, args, 2, &[None, Some(Ty::Text)], span);
                    Some(Ty::Bool)
                }
                "hasMethod" => {
                    self.ext_check_args(&label, args, 2, &[None, Some(Ty::Text)], span);
                    Some(Ty::Bool)
                }
                "enumVariant" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(Ty::option(Ty::Text))
                }
                "valueToJson" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(self.ext_result(Ty::Json, "JsonError"))
                }
                "isStruct" | "isEnum" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(Ty::Bool)
                }
                _ => None,
            },
            "debug" => match name {
                "assert" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bool), Some(Ty::Text)], span);
                    Some(Ty::Unit)
                }
                "assertEq" | "assertNotEqual" => {
                    self.require_arity(&label, args, 2, span);
                    let first = match args.first() {
                        Some(arg) => self.check_expr(&arg.value, None),
                        None => Ty::Unknown,
                    };
                    if let Some(arg) = args.get(1) {
                        let ty = self.check_expr(&arg.value, Some(&first));
                        self.expect(&ty, &first, arg.value.span);
                    }
                    if let Some(arg) = args.get(2) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    for arg in args.iter().skip(3) {
                        self.check_expr(&arg.value, None);
                    }
                    Some(Ty::Unit)
                }
                "assertNear" => {
                    self.ext_check_args(
                        &label,
                        args,
                        3,
                        &[
                            Some(Ty::Float),
                            Some(Ty::Float),
                            Some(Ty::Float),
                            Some(Ty::Text),
                        ],
                        span,
                    );
                    Some(Ty::Unit)
                }
                "print" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(Ty::Unit)
                }
                "dump" | "trace" => {
                    self.ext_check_args(&label, args, 0, &[None], span);
                    Some(Ty::Text)
                }
                "stackDepth" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "breakpoint" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Unit)
                }
                _ => None,
            },
            "test" => match name {
                "assertTrue" | "assertFalse" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bool), Some(Ty::Text)], span);
                    Some(Ty::Unit)
                }
                "assertEqual" | "assertNotEqual" => {
                    self.require_arity(&label, args, 2, span);
                    let first = match args.first() {
                        Some(arg) => self.check_expr(&arg.value, None),
                        None => Ty::Unknown,
                    };
                    if let Some(arg) = args.get(1) {
                        let ty = self.check_expr(&arg.value, Some(&first));
                        self.expect(&ty, &first, arg.value.span);
                    }
                    if let Some(arg) = args.get(2) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    for arg in args.iter().skip(3) {
                        self.check_expr(&arg.value, None);
                    }
                    Some(Ty::Unit)
                }
                "assertNear" => {
                    self.ext_check_args(
                        &label,
                        args,
                        3,
                        &[
                            Some(Ty::Float),
                            Some(Ty::Float),
                            Some(Ty::Float),
                            Some(Ty::Text),
                        ],
                        span,
                    );
                    Some(Ty::Unit)
                }
                "fail" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Unit)
                }
                "currentTest" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Text)
                }
                "group" => {
                    self.require_arity(&label, args, 2, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        self.check_callback(&label, arg, &[], &Ty::Unit);
                    }
                    Some(Ty::Unit)
                }
                "expectPanic" => {
                    self.require_arity(&label, args, 1, span);
                    if let Some(arg) = args.first() {
                        self.check_callback(&label, arg, &[], &Ty::Unit);
                    }
                    if let Some(arg) = args.get(1) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    Some(Ty::Unit)
                }
                _ => None,
            },
            "bench" => match name {
                "nowNanos" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "measure" => {
                    self.require_impure(&label, span);
                    self.require_arity(&label, args, 2, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                        self.expect(&ty, &Ty::Int, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        self.check_callback(&label, arg, &[], &Ty::Unit);
                    }
                    Some(Ty::Int)
                }
                "measureAverage" => {
                    self.require_impure(&label, span);
                    self.require_arity(&label, args, 2, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                        self.expect(&ty, &Ty::Int, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        self.check_callback(&label, arg, &[], &Ty::Unit);
                    }
                    Some(Ty::Float)
                }
                "run" => {
                    self.require_impure(&label, span);
                    self.require_arity(&label, args, 3, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                        self.expect(&ty, &Ty::Int, arg.value.span);
                    }
                    if let Some(arg) = args.get(2) {
                        self.check_callback(&label, arg, &[], &Ty::Unit);
                    }
                    Some(Ty::Text)
                }
                "report" => {
                    self.require_impure(&label, span);
                    self.require_arity(&label, args, 3, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Int));
                        self.expect(&ty, &Ty::Int, arg.value.span);
                    }
                    if let Some(arg) = args.get(2) {
                        self.check_callback(&label, arg, &[], &Ty::Unit);
                    }
                    Some(Ty::Unit)
                }
                "blackBox" => {
                    self.require_arity(&label, args, 1, span);
                    let value_ty = match args.first() {
                        Some(arg) => self.check_expr(&arg.value, None),
                        None => Ty::Unknown,
                    };
                    Some(value_ty)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Extended `std.sys`, `std.io`, `std.fs`, `std.time` and `std.cli` APIs.
    fn check_ext_namespace_sys(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let label = format!("std.{namespace}.{name}");
        let io = |inner: Ty| Ty::result(inner, BTreeSet::from(["IOError".to_string()]));
        match namespace {
            "sys" => match name {
                "env" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::option(Ty::Text))
                }
                "setEnv" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "removeEnv" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "envKeys" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::list(Ty::Text))
                }
                "currentDir" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(io(Ty::Text))
                }
                "setCurrentDir" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "tempDir" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Text)
                }
                "homeDir" | "exePath" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::option(Ty::Text))
                }
                "processId" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "args" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::list(Ty::Text))
                }
                "sleep" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                    Some(Ty::Unit)
                }
                "monotonicMillis" | "nowMillis" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "cpuCount" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "spawn" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(
                        &label,
                        args,
                        2,
                        &[Some(Ty::Text), Some(Ty::list(Ty::Text))],
                        span,
                    );
                    Some(io(Ty::ChildProcess))
                }
                "runPipeline" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(
                        &label,
                        args,
                        1,
                        &[Some(Ty::list(Ty::list(Ty::Text)))],
                        span,
                    );
                    Some(io(Ty::ProcessOutput))
                }
                _ => None,
            },
            "io" => match name {
                "bufferedReader" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::File)], span);
                    Some(Ty::BufferedReader)
                }
                "bufferedWriter" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::File)], span);
                    Some(Ty::BufferedWriter)
                }
                "memoryReader" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::BufferedReader)
                }
                "memoryWriter" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::BufferedWriter)
                }
                "copy" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(
                        &label,
                        args,
                        2,
                        &[Some(Ty::BufferedReader), Some(Ty::BufferedWriter)],
                        span,
                    );
                    Some(io(Ty::Int))
                }
                _ => None,
            },
            "fs" => match name {
                "readText" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Text))
                }
                "writeText" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "appendText" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "readBytes" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::list(Ty::Int)))
                }
                "writeBytes" => {
                    self.require_impure(&label, span);
                    self.require_arity(&label, args, 2, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    self.check_int_list_argument(&label, args, 1);
                    Some(io(Ty::Unit))
                }
                "exists" | "isFile" | "isDir" | "isSymlink" | "isReadOnly" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Bool)
                }
                "createDir" | "createDirAll" | "removeFile" | "removeDir" | "removeDirAll" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "listDir" | "walk" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::list(Ty::Text)))
                }
                "copy" | "rename" | "symlink" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(io(Ty::Unit))
                }
                "size" | "modifiedMillis" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Int))
                }
                "setReadOnly" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Bool)], span);
                    Some(io(Ty::Unit))
                }
                "metadata" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Json))
                }
                "readLink" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Text))
                }
                "createTempFile" | "createTempDir" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Text))
                }
                "tempDir" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Text)
                }
                _ => None,
            },
            "time" => match name {
                "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes" | "fromHours" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                    Some(Ty::Duration)
                }
                "toDateTime" | "unixEpoch" => {
                    if name == "unixEpoch" {
                        self.ext_check_args(&label, args, 0, &[], span);
                    } else {
                        self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                    }
                    Some(Ty::DateTime)
                }
                "now" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::DateTime)
                }
                "nowMillis" | "nowNanos" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Int)
                }
                "parseDateTime" | "parseDate" | "parseDateTimePortable" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(self.ext_result(Ty::DateTime, "ParseError"))
                }
                "dateTimeFromParts" => {
                    self.ext_check_args(
                        &label,
                        args,
                        6,
                        &[
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                        ],
                        span,
                    );
                    Some(self.ext_result(Ty::DateTime, "ParseError"))
                }
                "durationBetween" => {
                    self.ext_check_args(
                        &label,
                        args,
                        2,
                        &[Some(Ty::DateTime), Some(Ty::DateTime)],
                        span,
                    );
                    Some(Ty::Duration)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Extended `std.data` and `std.text` functions: JSON Lines, streaming row
    /// callbacks, XML helpers, UTF-32, Unicode normalization and character
    /// classification.
    fn check_ext_namespace_data(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let label = format!("std.{namespace}.{name}");
        let parse = |inner: Ty| Ty::result(inner, BTreeSet::from(["ParseError".to_string()]));
        match namespace {
            "text" => match name {
                "encodeUtf32Le" | "encodeUtf32Be" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::list(Ty::Int))
                }
                "decodeUtf32Le" | "decodeUtf32Be" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::list(Ty::Int))], span);
                    Some(parse(Ty::Text))
                }
                "normalizeNfc" | "normalizeNfd" | "stripAccents" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Text)
                }
                "isDigit" | "isLetter" | "isAlphabetic" | "isUppercase" | "isLowercase"
                | "isWhitespace" | "isAlphanumeric" | "isControl" | "isPunctuation" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Char)], span);
                    Some(Ty::Bool)
                }
                _ => None,
            },
            "data" => match name {
                "parseJsonLines" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(parse(Ty::list(Ty::Json)))
                }
                "formatJsonLines" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::list(Ty::Json))], span);
                    Some(parse(Ty::Text))
                }
                "forEachCsvRow" => {
                    self.require_arity(&label, args, 2, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        self.check_callback(&label, arg, &[Ty::list(Ty::Text)], &Ty::Unit);
                    }
                    Some(parse(Ty::Int))
                }
                "forEachJsonLine" => {
                    self.require_arity(&label, args, 2, span);
                    if let Some(arg) = args.first() {
                        let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                        self.expect(&ty, &Ty::Text, arg.value.span);
                    }
                    if let Some(arg) = args.get(1) {
                        self.check_callback(&label, arg, &[Ty::Json], &Ty::Unit);
                    }
                    Some(parse(Ty::Int))
                }
                "xmlEscape" | "xmlUnescape" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Text)
                }
                "writeCsvRow" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::list(Ty::Text))], span);
                    Some(Ty::Text)
                }
                "formatXmlPretty" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Json)], span);
                    Some(parse(Ty::Text))
                }
                "serializeToJson" => {
                    self.ext_check_args(&label, args, 1, &[None], span);
                    Some(parse(Ty::Json))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// `std.db`, `std.media` and `std.gui`.
    fn check_ext_namespace_db_media_gui(
        &mut self,
        namespace: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let label = format!("std.{namespace}.{name}");
        let db = |inner: Ty| Ty::result(inner, BTreeSet::from(["DbError".to_string()]));
        let media = |inner: Ty| Ty::result(inner, BTreeSet::from(["MediaError".to_string()]));
        match namespace {
            "db" => match name {
                "open" | "openPersistent" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(db(Ty::Database))
                }
                "inMemory" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Database)
                }
                "fromJson" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(db(Ty::Database))
                }
                "isAvailable" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Bool)
                }
                _ => None,
            },
            "media" => match name {
                "newImage" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Int), Some(Ty::Int)], span);
                    Some(media(Ty::Image))
                }
                "newImageFilled" => {
                    self.ext_check_args(
                        &label,
                        args,
                        6,
                        &[
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                            Some(Ty::Int),
                        ],
                        span,
                    );
                    Some(media(Ty::Image))
                }
                "imageFromRgba" => {
                    self.ext_check_args(
                        &label,
                        args,
                        3,
                        &[Some(Ty::Int), Some(Ty::Int), Some(Ty::Bytes)],
                        span,
                    );
                    Some(media(Ty::Image))
                }
                "imageFromPpm" | "imageFromBmp" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bytes)], span);
                    Some(media(Ty::Image))
                }
                "loadImage" => {
                    self.require_impure(&label, span);
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(media(Ty::Image))
                }
                "encodeWav" => {
                    self.ext_check_args(
                        &label,
                        args,
                        2,
                        &[Some(Ty::list(Ty::Float)), Some(Ty::Int)],
                        span,
                    );
                    Some(media(Ty::Bytes))
                }
                "wavSamples" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bytes)], span);
                    Some(media(Ty::list(Ty::Float)))
                }
                "wavSampleRate" | "wavChannels" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Bytes)], span);
                    Some(media(Ty::Int))
                }
                _ => None,
            },
            "gui" => match name {
                "label" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Json)
                }
                "button" | "textField" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Text)], span);
                    Some(Ty::Json)
                }
                "checkbox" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Text), Some(Ty::Bool)], span);
                    Some(Ty::Json)
                }
                "column" | "row" | "stack" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::list(Ty::Json))], span);
                    Some(Ty::Json)
                }
                "spacer" | "divider" => {
                    self.ext_check_args(&label, args, 0, &[], span);
                    Some(Ty::Json)
                }
                "padding" | "spacing" | "width" | "height" | "grow" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Json), Some(Ty::Int)], span);
                    Some(Ty::Json)
                }
                "background" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Json), Some(Ty::Text)], span);
                    Some(Ty::Json)
                }
                "renderSvg" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Json), Some(Ty::Text)], span);
                    Some(Ty::Text)
                }
                "layout" => {
                    self.ext_check_args(
                        &label,
                        args,
                        3,
                        &[Some(Ty::Json), Some(Ty::Int), Some(Ty::Int)],
                        span,
                    );
                    Some(Ty::result(
                        Ty::Json,
                        BTreeSet::from(["ParseError".to_string()]),
                    ))
                }
                "hitTest" => {
                    self.ext_check_args(
                        &label,
                        args,
                        3,
                        &[Some(Ty::Json), Some(Ty::Int), Some(Ty::Int)],
                        span,
                    );
                    Some(Ty::option(Ty::Json))
                }
                "dispatch" => {
                    self.ext_check_args(&label, args, 2, &[Some(Ty::Json), Some(Ty::Json)], span);
                    Some(Ty::Json)
                }
                "renderText" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Json)], span);
                    Some(Ty::Text)
                }
                "theme" => {
                    self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                    Some(Ty::Json)
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn check_ext_static(
        &mut self,
        type_name: &str,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let label = format!("{type_name}.{name}");
        let parse = |inner: Ty| Ty::result(inner, BTreeSet::from(["ParseError".to_string()]));
        match (type_name, name) {
            ("Duration", "zero") => {
                self.ext_check_args(&label, args, 0, &[], span);
                Some(Ty::Duration)
            }
            (
                "Duration",
                "fromNanos" | "fromMillis" | "fromSeconds" | "fromMinutes" | "fromHours",
            ) => {
                self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                Some(Ty::Duration)
            }
            ("DateTime", "now") => {
                self.require_impure(&label, span);
                self.ext_check_args(&label, args, 0, &[], span);
                Some(Ty::DateTime)
            }
            ("DateTime", "unixEpoch") => {
                self.ext_check_args(&label, args, 0, &[], span);
                Some(Ty::DateTime)
            }
            ("DateTime", "fromMillis") => {
                self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                Some(Ty::DateTime)
            }
            ("DateTime", "parse") => {
                self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                Some(parse(Ty::DateTime))
            }
            ("DateTime", "fromParts") => {
                self.ext_check_args(
                    &label,
                    args,
                    6,
                    &[
                        Some(Ty::Int),
                        Some(Ty::Int),
                        Some(Ty::Int),
                        Some(Ty::Int),
                        Some(Ty::Int),
                        Some(Ty::Int),
                    ],
                    span,
                );
                Some(parse(Ty::DateTime))
            }
            ("Database", "open") => {
                self.require_impure(&label, span);
                self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                Some(Ty::result(
                    Ty::Database,
                    BTreeSet::from(["DbError".to_string()]),
                ))
            }
            ("Database", "inMemory") => {
                self.ext_check_args(&label, args, 0, &[], span);
                Some(Ty::Database)
            }
            ("Image", "new") => {
                self.ext_check_args(&label, args, 2, &[Some(Ty::Int), Some(Ty::Int)], span);
                Some(Ty::result(
                    Ty::Image,
                    BTreeSet::from(["MediaError".to_string()]),
                ))
            }
            ("Image", "fromPpm" | "fromBmp") => {
                self.ext_check_args(&label, args, 1, &[Some(Ty::Bytes)], span);
                Some(Ty::result(
                    Ty::Image,
                    BTreeSet::from(["MediaError".to_string()]),
                ))
            }
            ("AtomicInt", "new") => {
                self.ext_check_args(&label, args, 1, &[Some(Ty::Int)], span);
                Some(Ty::AtomicInt)
            }
            ("TaskQueue", "new") => {
                self.ext_check_args(&label, args, 0, &[], span);
                Some(Ty::TaskQueue)
            }
            ("BufferedReader", "memory") => {
                self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                Some(Ty::BufferedReader)
            }
            ("BufferedWriter", "memory") => {
                self.ext_check_args(&label, args, 0, &[], span);
                Some(Ty::BufferedWriter)
            }
            (_, "default") => {
                if let Some(info) = self.structs.get(type_name).cloned() {
                    if info.generics.is_empty() {
                        self.ext_check_args(&label, args, 0, &[], span);
                        let ty = Ty::Named(type_name.to_string());
                        if !self.type_implements_trait(&ty, "Default", &[]) {
                            self.error(
                                "T096",
                                format!("`{type_name}` does not implement trait `Default`"),
                                span,
                            );
                        }
                        Some(ty)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub(super) fn check_ext_generic(
        &mut self,
        namespace: &str,
        name: &str,
        type_args: &[TypeExpr],
        args: &[Arg],
        span: Span,
        expected: Option<&Ty>,
    ) -> Option<Ty> {
        let label = format!("std.{namespace}.{name}");
        let parse = |inner: Ty| Ty::result(inner, BTreeSet::from(["ParseError".to_string()]));
        match (namespace, name) {
            ("concurrent", "channel") => {
                if args.len() != 0 {
                    self.error("T031", format!("`{label}` takes no arguments"), span);
                }
                let inner = if let Some(ty) = type_args.first() {
                    self.resolve_type(ty)
                } else if let Some(Ty::Channel(inner)) = expected {
                    (**inner).clone()
                } else {
                    self.error(
                        "T033",
                        format!("cannot infer the element type of `{label}`; add a type annotation or explicit type argument"),
                        span,
                    );
                    Ty::Unknown
                };
                Some(Ty::Channel(Box::new(inner)))
            }
            ("concurrent", "mutex") => {
                if type_args.len() > 1 {
                    self.error("T008", "`Mutex` takes one type argument", span);
                }
                let declared = type_args.first().map(|ty| self.resolve_type(ty));
                let value_ty = match args.first() {
                    Some(arg) => {
                        let ty = self.check_expr(&arg.value, declared.as_ref());
                        if let Some(declared) = &declared {
                            self.expect(&ty, declared, arg.value.span);
                        }
                        declared.clone().unwrap_or(ty)
                    }
                    None => {
                        self.error("T031", format!("`{label}` takes one value"), span);
                        declared.unwrap_or(Ty::Unknown)
                    }
                };
                for arg in args.iter().skip(1) {
                    self.check_expr(&arg.value, None);
                }
                Some(Ty::Mutex(Box::new(value_ty)))
            }
            ("concurrent", "parallelMap") => {
                let element = if let Some(ty) = type_args.first() {
                    self.resolve_type(ty)
                } else {
                    self.check_list_argument(&label, args, 0)
                };
                let mapped_declared = type_args.get(1).map(|ty| self.resolve_type(ty));
                if type_args.len() != 2 {
                    self.error("T008", "`parallelMap` takes two type arguments", span);
                }
                let mapped = match args.get(1) {
                    Some(arg) => {
                        let ret = mapped_declared.clone().unwrap_or(Ty::Unknown);
                        self.check_callback(&label, arg, &[element.clone()], &ret)
                    }
                    None => mapped_declared.unwrap_or(Ty::Unknown),
                };
                Some(Ty::list(mapped))
            }
            ("data", "serialize") => {
                let declared = type_args.first().map(|ty| self.resolve_type(ty));
                let value_ty = match args.first() {
                    Some(arg) => {
                        let ty = self.check_expr(&arg.value, declared.as_ref());
                        if let Some(declared) = &declared {
                            self.expect(&ty, declared, arg.value.span);
                        }
                        declared.clone().unwrap_or(ty)
                    }
                    None => {
                        self.error("T031", format!("`{label}` takes one value"), span);
                        declared.unwrap_or(Ty::Unknown)
                    }
                };
                if value_ty != Ty::Unknown
                    && !self.type_implements_trait(&value_ty, "Serializable", &[])
                {
                    self.error(
                        "T095",
                        format!("`{value_ty}` does not implement trait `Serializable`"),
                        span,
                    );
                }
                Some(Ty::Text)
            }
            ("data", "deserialize") | ("data", "fromJson") => {
                if type_args.len() != 1 {
                    self.error(
                        "T008",
                        format!("`{label}` takes one type argument, such as `{label}<User>(text)`"),
                        span,
                    );
                    return Some(Ty::Unknown);
                }
                self.ext_check_args(&label, args, 1, &[Some(Ty::Text)], span);
                let target = self.resolve_type(&type_args[0]);
                Some(parse(target))
            }
            ("debug", "assertEq" | "assertNotEqual")
            | ("test", "assertEqual" | "assertNotEqual") => {
                if type_args.len() > 1 {
                    self.error("T008", "this function takes one type argument", span);
                }
                let declared = type_args.first().map(|ty| self.resolve_type(ty));
                let first = match args.first() {
                    Some(arg) => {
                        let ty = self.check_expr(&arg.value, declared.as_ref());
                        if let Some(declared) = &declared {
                            self.expect(&ty, declared, arg.value.span);
                        }
                        declared.clone().unwrap_or(ty)
                    }
                    None => declared.clone().unwrap_or(Ty::Unknown),
                };
                if let Some(arg) = args.get(1) {
                    let ty = self.check_expr(&arg.value, Some(&first));
                    self.expect(&ty, &first, arg.value.span);
                } else {
                    self.error("T031", format!("`{label}` takes two values"), span);
                }
                if let Some(arg) = args.get(2) {
                    let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                    self.expect(&ty, &Ty::Text, arg.value.span);
                }
                if first != Ty::Unknown && !self.type_implements_trait(&first, "Equatable", &[]) {
                    self.error(
                        "T095",
                        format!("`{first}` does not implement trait `Equatable`"),
                        span,
                    );
                }
                Some(Ty::Unit)
            }
            ("bench", "blackBox") => {
                if type_args.len() > 1 {
                    self.error("T008", "`blackBox` takes one type argument", span);
                }
                let declared = type_args.first().map(|ty| self.resolve_type(ty));
                match args.first() {
                    Some(arg) => {
                        let ty = self.check_expr(&arg.value, declared.as_ref());
                        if let Some(declared) = &declared {
                            self.expect(&ty, declared, arg.value.span);
                            Some(declared.clone())
                        } else {
                            Some(ty)
                        }
                    }
                    None => {
                        self.error("T031", "`std.bench.blackBox` takes one value", span);
                        Some(declared.unwrap_or(Ty::Unknown))
                    }
                }
            }
            _ => None,
        }
    }

    pub(super) fn check_ext_method(
        &mut self,
        receiver_ty: &Ty,
        name: &str,
        args: &[Arg],
        span: Span,
    ) -> Option<Ty> {
        let io = |inner: Ty| Ty::result(inner, BTreeSet::from(["IOError".to_string()]));
        match receiver_ty {
            Ty::Duration => {
                let label = "Duration";
                match name {
                    "asNanos" | "asMillis" | "asSeconds" | "asMinutes" | "asHours" | "asDays" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Int)
                    }
                    "asFloatSeconds" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Float)
                    }
                    "isZero" | "isNegative" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Bool)
                    }
                    "abs" | "negate" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Duration)
                    }
                    "plus" | "minus" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::Duration)], span);
                        Some(Ty::Duration)
                    }
                    "multipliedBy" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::Float)], span);
                        Some(Ty::Duration)
                    }
                    "toMillis" | "toSeconds" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Int)
                    }
                    _ => None,
                }
            }
            Ty::DateTime => {
                let label = "DateTime";
                match name {
                    "epochMillis" | "epochSeconds" | "year" | "month" | "day" | "hour"
                    | "minute" | "second" | "millisecond" | "weekday" | "dayOfYear"
                    | "zoneOffsetMinutes" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Int)
                    }
                    "add" | "subtract" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::Duration)], span);
                        Some(Ty::DateTime)
                    }
                    "difference" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::DateTime)], span);
                        Some(Ty::Duration)
                    }
                    "isBefore" | "isAfter" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::DateTime)], span);
                        Some(Ty::Bool)
                    }
                    "formatIso" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::Text)
                    }
                    "format" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::Text)], span);
                        Some(Ty::Text)
                    }
                    "withZoneOffset" => {
                        self.ext_check_args(label, args, 1, &[Some(Ty::Int)], span);
                        Some(Ty::DateTime)
                    }
                    "toUtc" => {
                        self.ext_check_args(label, args, 0, &[], span);
                        Some(Ty::DateTime)
                    }
                    _ => None,
                }
            }
            Ty::Channel(inner) => {
                let element = (**inner).clone();
                match name {
                    "send" | "trySend" => {
                        self.ext_check_args("Channel.send", args, 1, &[Some(element)], span);
                        Some(Ty::Bool)
                    }
                    "recv" | "tryRecv" => {
                        self.ext_check_args("Channel.recv", args, 0, &[], span);
                        Some(Ty::option(element))
                    }
                    "close" => {
                        self.ext_check_args("Channel.close", args, 0, &[], span);
                        Some(Ty::Unit)
                    }
                    "isClosed" | "isEmpty" => {
                        self.ext_check_args("Channel", args, 0, &[], span);
                        Some(Ty::Bool)
                    }
                    "len" => {
                        self.ext_check_args("Channel.len", args, 0, &[], span);
                        Some(Ty::Int)
                    }
                    _ => None,
                }
            }
            Ty::Mutex(inner) => {
                let element = (**inner).clone();
                match name {
                    "get" => {
                        self.ext_check_args("Mutex.get", args, 0, &[], span);
                        Some(element)
                    }
                    "set" => {
                        self.ext_check_args("Mutex.set", args, 1, &[Some(element)], span);
                        Some(Ty::Unit)
                    }
                    "replace" => {
                        self.ext_check_args(
                            "Mutex.replace",
                            args,
                            1,
                            &[Some(element.clone())],
                            span,
                        );
                        Some(element)
                    }
                    "update" => {
                        self.require_arity("Mutex.update", args, 1, span);
                        if let Some(arg) = args.first() {
                            self.check_callback("Mutex.update", arg, &[element.clone()], &element);
                        }
                        Some(element)
                    }
                    _ => None,
                }
            }
            Ty::AtomicInt => match name {
                "load" => {
                    self.ext_check_args("AtomicInt.load", args, 0, &[], span);
                    Some(Ty::Int)
                }
                "store" => {
                    self.ext_check_args("AtomicInt.store", args, 1, &[Some(Ty::Int)], span);
                    Some(Ty::Unit)
                }
                "add" | "sub" | "fetchAdd" | "exchange" => {
                    self.ext_check_args("AtomicInt", args, 1, &[Some(Ty::Int)], span);
                    Some(Ty::Int)
                }
                "compareExchange" => {
                    self.ext_check_args(
                        "AtomicInt.compareExchange",
                        args,
                        2,
                        &[Some(Ty::Int), Some(Ty::Int)],
                        span,
                    );
                    Some(Ty::Bool)
                }
                _ => None,
            },
            Ty::TaskQueue => match name {
                "push" => {
                    self.require_arity("TaskQueue.push", args, 1, span);
                    if let Some(arg) = args.first() {
                        self.check_callback("TaskQueue.push", arg, &[], &Ty::Unit);
                    }
                    Some(Ty::Unit)
                }
                "runNext" => {
                    self.ext_check_args("TaskQueue.runNext", args, 0, &[], span);
                    Some(Ty::Bool)
                }
                "runAll" | "len" => {
                    self.ext_check_args("TaskQueue", args, 0, &[], span);
                    Some(Ty::Int)
                }
                "isEmpty" => {
                    self.ext_check_args("TaskQueue.isEmpty", args, 0, &[], span);
                    Some(Ty::Bool)
                }
                "clear" => {
                    self.ext_check_args("TaskQueue.clear", args, 0, &[], span);
                    Some(Ty::Unit)
                }
                _ => None,
            },
            Ty::BufferedReader => match name {
                "readLine" => {
                    self.ext_check_args("BufferedReader.readLine", args, 0, &[], span);
                    Some(io(Ty::option(Ty::Text)))
                }
                "readAll" | "readToEnd" => {
                    self.ext_check_args("BufferedReader.readAll", args, 0, &[], span);
                    Some(io(Ty::Text))
                }
                "readChunk" | "readBytes" => {
                    self.ext_check_args(
                        "BufferedReader.readChunk",
                        args,
                        1,
                        &[Some(Ty::Int)],
                        span,
                    );
                    Some(io(Ty::list(Ty::Int)))
                }
                "close" => {
                    self.ext_check_args("BufferedReader.close", args, 0, &[], span);
                    Some(Ty::Unit)
                }
                _ => None,
            },
            Ty::BufferedWriter => match name {
                "write" | "writeLine" => {
                    self.ext_check_args("BufferedWriter.write", args, 1, &[Some(Ty::Text)], span);
                    Some(io(Ty::Int))
                }
                "writeBytes" => {
                    self.ext_check_args(
                        "BufferedWriter.writeBytes",
                        args,
                        1,
                        &[Some(Ty::list(Ty::Int))],
                        span,
                    );
                    Some(io(Ty::Int))
                }
                "flush" => {
                    self.ext_check_args("BufferedWriter.flush", args, 0, &[], span);
                    Some(io(Ty::Unit))
                }
                "close" => {
                    self.ext_check_args("BufferedWriter.close", args, 0, &[], span);
                    Some(Ty::Unit)
                }
                "contents" => {
                    self.ext_check_args("BufferedWriter.contents", args, 0, &[], span);
                    Some(Ty::Text)
                }
                "byteLen" => {
                    self.ext_check_args("BufferedWriter.byteLen", args, 0, &[], span);
                    Some(Ty::Int)
                }
                _ => None,
            },
            Ty::TcpStream => {
                let net = |inner: Ty| Ty::result(inner, BTreeSet::from(["NetError".to_string()]));
                self.require_impure("TcpStream", span);
                match name {
                    "write" => {
                        self.ext_check_args("TcpStream.write", args, 1, &[Some(Ty::Text)], span);
                        Some(net(Ty::Int))
                    }
                    "writeBytes" => {
                        self.ext_check_args(
                            "TcpStream.writeBytes",
                            args,
                            1,
                            &[Some(Ty::Bytes)],
                            span,
                        );
                        Some(net(Ty::Int))
                    }
                    "read" => {
                        self.ext_check_args("TcpStream.read", args, 1, &[Some(Ty::Int)], span);
                        Some(net(Ty::Text))
                    }
                    "readBytes" => {
                        self.ext_check_args("TcpStream.readBytes", args, 1, &[Some(Ty::Int)], span);
                        Some(net(Ty::Bytes))
                    }
                    "readLine" => {
                        self.ext_check_args("TcpStream.readLine", args, 0, &[], span);
                        Some(net(Ty::option(Ty::Text)))
                    }
                    "readToEnd" => {
                        self.ext_check_args("TcpStream.readToEnd", args, 0, &[], span);
                        Some(net(Ty::Text))
                    }
                    "setTimeout" => {
                        self.ext_check_args(
                            "TcpStream.setTimeout",
                            args,
                            1,
                            &[Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::Unit)
                    }
                    "peerAddress" | "localAddress" => {
                        self.ext_check_args("TcpStream", args, 0, &[], span);
                        Some(net(Ty::Text))
                    }
                    "shutdownWrite" | "close" => {
                        self.ext_check_args("TcpStream", args, 0, &[], span);
                        Some(Ty::Unit)
                    }
                    _ => None,
                }
            }
            Ty::TcpListener => {
                let net = |inner: Ty| Ty::result(inner, BTreeSet::from(["NetError".to_string()]));
                self.require_impure("TcpListener", span);
                match name {
                    "accept" => {
                        self.ext_check_args("TcpListener.accept", args, 0, &[], span);
                        Some(net(Ty::TcpStream))
                    }
                    "localPort" => {
                        self.ext_check_args("TcpListener.localPort", args, 0, &[], span);
                        Some(net(Ty::Int))
                    }
                    "setNonblocking" => {
                        self.ext_check_args(
                            "TcpListener.setNonblocking",
                            args,
                            1,
                            &[Some(Ty::Bool)],
                            span,
                        );
                        Some(Ty::Unit)
                    }
                    "close" => {
                        self.ext_check_args("TcpListener.close", args, 0, &[], span);
                        Some(Ty::Unit)
                    }
                    _ => None,
                }
            }
            Ty::UdpSocket => {
                let net = |inner: Ty| Ty::result(inner, BTreeSet::from(["NetError".to_string()]));
                self.require_impure("UdpSocket", span);
                match name {
                    "sendTo" => {
                        self.ext_check_args(
                            "UdpSocket.sendTo",
                            args,
                            3,
                            &[Some(Ty::Text), Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(net(Ty::Int))
                    }
                    "sendBytesTo" => {
                        self.ext_check_args(
                            "UdpSocket.sendBytesTo",
                            args,
                            3,
                            &[Some(Ty::Bytes), Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(net(Ty::Int))
                    }
                    "recvFrom" => {
                        self.ext_check_args("UdpSocket.recvFrom", args, 1, &[Some(Ty::Int)], span);
                        Some(net(Ty::Text))
                    }
                    "recvBytesFrom" => {
                        self.ext_check_args(
                            "UdpSocket.recvBytesFrom",
                            args,
                            1,
                            &[Some(Ty::Int)],
                            span,
                        );
                        Some(net(Ty::Bytes))
                    }
                    "lastPeerAddress" => {
                        self.ext_check_args("UdpSocket.lastPeerAddress", args, 0, &[], span);
                        Some(net(Ty::Text))
                    }
                    "setTimeout" => {
                        self.ext_check_args(
                            "UdpSocket.setTimeout",
                            args,
                            1,
                            &[Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::Unit)
                    }
                    "close" => {
                        self.ext_check_args("UdpSocket.close", args, 0, &[], span);
                        Some(Ty::Unit)
                    }
                    _ => None,
                }
            }
            Ty::Database => {
                let db = |inner: Ty| Ty::result(inner, BTreeSet::from(["DbError".to_string()]));
                match name {
                    "createTable" | "dropTable" => {
                        self.ext_check_args("Database", args, 1, &[Some(Ty::Text)], span);
                        Some(db(Ty::Unit))
                    }
                    "tables" => {
                        self.ext_check_args("Database.tables", args, 0, &[], span);
                        Some(Ty::list(Ty::Text))
                    }
                    "insert" => {
                        self.ext_check_args(
                            "Database.insert",
                            args,
                            2,
                            &[Some(Ty::Text), Some(Ty::Json)],
                            span,
                        );
                        Some(db(Ty::Int))
                    }
                    "all" => {
                        self.ext_check_args("Database.all", args, 1, &[Some(Ty::Text)], span);
                        Some(db(Ty::list(Ty::Json)))
                    }
                    "get" => {
                        self.ext_check_args(
                            "Database.get",
                            args,
                            2,
                            &[Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(db(Ty::option(Ty::Json)))
                    }
                    "update" => {
                        self.ext_check_args(
                            "Database.update",
                            args,
                            3,
                            &[Some(Ty::Text), Some(Ty::Int), Some(Ty::Json)],
                            span,
                        );
                        Some(db(Ty::Bool))
                    }
                    "delete" => {
                        self.ext_check_args(
                            "Database.delete",
                            args,
                            2,
                            &[Some(Ty::Text), Some(Ty::Int)],
                            span,
                        );
                        Some(db(Ty::Bool))
                    }
                    "count" => {
                        self.ext_check_args("Database.count", args, 1, &[Some(Ty::Text)], span);
                        Some(db(Ty::Int))
                    }
                    "ids" => {
                        self.ext_check_args("Database.ids", args, 1, &[Some(Ty::Text)], span);
                        Some(db(Ty::list(Ty::Int)))
                    }
                    "find" => {
                        self.require_arity("Database.find", args, 2, span);
                        if let Some(arg) = args.first() {
                            let ty = self.check_expr(&arg.value, Some(&Ty::Text));
                            self.expect(&ty, &Ty::Text, arg.value.span);
                        }
                        if let Some(arg) = args.get(1) {
                            self.check_callback("Database.find", arg, &[Ty::Json], &Ty::Bool);
                        }
                        Some(db(Ty::list(Ty::Json)))
                    }
                    "save" => {
                        self.require_impure("Database.save", span);
                        self.ext_check_args("Database.save", args, 0, &[], span);
                        Some(db(Ty::Unit))
                    }
                    "toJson" => {
                        self.ext_check_args("Database.toJson", args, 0, &[], span);
                        Some(Ty::Json)
                    }
                    "close" => {
                        self.ext_check_args("Database.close", args, 0, &[], span);
                        Some(Ty::Unit)
                    }
                    "path" => {
                        self.ext_check_args("Database.path", args, 0, &[], span);
                        Some(Ty::Text)
                    }
                    _ => None,
                }
            }
            Ty::Image => {
                let media =
                    |inner: Ty| Ty::result(inner, BTreeSet::from(["MediaError".to_string()]));
                match name {
                    "width" | "height" => {
                        self.ext_check_args("Image", args, 0, &[], span);
                        Some(Ty::Int)
                    }
                    "getPixel" | "pixelAt" => {
                        self.ext_check_args(
                            "Image.getPixel",
                            args,
                            2,
                            &[Some(Ty::Int), Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::option(Ty::list(Ty::Int)))
                    }
                    "setPixel" => {
                        self.ext_check_args(
                            "Image.setPixel",
                            args,
                            6,
                            &[
                                Some(Ty::Int),
                                Some(Ty::Int),
                                Some(Ty::Int),
                                Some(Ty::Int),
                                Some(Ty::Int),
                                Some(Ty::Int),
                            ],
                            span,
                        );
                        Some(media(Ty::Unit))
                    }
                    "fill" => {
                        self.ext_check_args(
                            "Image.fill",
                            args,
                            4,
                            &[Some(Ty::Int), Some(Ty::Int), Some(Ty::Int), Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::Unit)
                    }
                    "filled" => {
                        self.ext_check_args(
                            "Image.filled",
                            args,
                            4,
                            &[Some(Ty::Int), Some(Ty::Int), Some(Ty::Int), Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::Image)
                    }
                    "blit" => {
                        self.ext_check_args(
                            "Image.blit",
                            args,
                            3,
                            &[Some(Ty::Image), Some(Ty::Int), Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::Unit)
                    }
                    "blitted" => {
                        self.ext_check_args(
                            "Image.blitted",
                            args,
                            3,
                            &[Some(Ty::Image), Some(Ty::Int), Some(Ty::Int)],
                            span,
                        );
                        Some(Ty::Image)
                    }
                    "crop" | "cropped" => {
                        self.ext_check_args(
                            "Image.crop",
                            args,
                            4,
                            &[Some(Ty::Int), Some(Ty::Int), Some(Ty::Int), Some(Ty::Int)],
                            span,
                        );
                        Some(media(Ty::Image))
                    }
                    "flipHorizontal" | "flipVertical" | "grayscale" | "invert" => {
                        self.ext_check_args("Image", args, 0, &[], span);
                        Some(Ty::Unit)
                    }
                    "flippedHorizontal" | "flippedVertical" | "grayscaled" | "inverted" => {
                        self.ext_check_args("Image", args, 0, &[], span);
                        Some(Ty::Image)
                    }
                    "toRgba" | "toPpm" | "toBmp" | "pixels" => {
                        self.ext_check_args("Image", args, 0, &[], span);
                        Some(Ty::Bytes)
                    }
                    "savePpm" | "saveBmp" => {
                        self.require_impure("Image.save", span);
                        self.ext_check_args("Image.save", args, 1, &[Some(Ty::Text)], span);
                        Some(media(Ty::Unit))
                    }
                    _ => None,
                }
            }
            Ty::ChildProcess => {
                let io = |inner: Ty| Ty::result(inner, BTreeSet::from(["IOError".to_string()]));
                self.require_impure("Child", span);
                match name {
                    "id" | "exitCode" | "isRunning" => {
                        self.ext_check_args("Child", args, 0, &[], span);
                        Some(if name == "id" { Ty::Int } else { Ty::Bool })
                    }
                    "writeStdin" => {
                        self.ext_check_args("Child.writeStdin", args, 1, &[Some(Ty::Text)], span);
                        Some(io(Ty::Unit))
                    }
                    "closeStdin" => {
                        self.ext_check_args("Child.closeStdin", args, 0, &[], span);
                        Some(io(Ty::Unit))
                    }
                    "readStdout" | "readStderr" => {
                        self.ext_check_args("Child.read", args, 0, &[], span);
                        Some(io(Ty::Text))
                    }
                    "readLineStdout" => {
                        self.ext_check_args("Child.readLineStdout", args, 0, &[], span);
                        Some(io(Ty::option(Ty::Text)))
                    }
                    "wait" => {
                        self.ext_check_args("Child.wait", args, 0, &[], span);
                        Some(io(Ty::Int))
                    }
                    "tryWait" => {
                        self.ext_check_args("Child.tryWait", args, 0, &[], span);
                        Some(io(Ty::option(Ty::Int)))
                    }
                    "kill" => {
                        self.ext_check_args("Child.kill", args, 0, &[], span);
                        Some(io(Ty::Unit))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
