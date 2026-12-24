//! Pure helpers for `std.cli`: argument parsing, help rendering and simple
//! terminal output builders. No external dependencies and no host access.

#[derive(Clone, Debug)]
pub struct FlagSpec {
    pub long: String,
    pub short: Option<String>,
    pub help: String,
}

#[derive(Clone, Debug)]
pub struct OptionSpec {
    pub long: String,
    pub short: Option<String>,
    pub help: String,
}

#[derive(Clone, Debug)]
pub struct PositionalSpec {
    pub name: String,
    pub help: String,
    pub required: bool,
}

#[derive(Clone, Debug, Default)]
pub struct CommandSpec {
    pub name: String,
    pub description: String,
    pub flags: Vec<FlagSpec>,
    pub options: Vec<OptionSpec>,
    pub positionals: Vec<PositionalSpec>,
    pub subcommands: Vec<CommandSpec>,
}

impl CommandSpec {
    pub fn new(name: &str, description: &str) -> CommandSpec {
        CommandSpec {
            name: name.to_string(),
            description: description.to_string(),
            flags: Vec::new(),
            options: Vec::new(),
            positionals: Vec::new(),
            subcommands: Vec::new(),
        }
    }

    pub fn add_flag(&mut self, long: &str, short: Option<&str>, help: &str) {
        self.flags.push(FlagSpec {
            long: long.to_string(),
            short: short.map(str::to_string),
            help: help.to_string(),
        });
    }

    pub fn add_option(&mut self, long: &str, short: Option<&str>, help: &str) {
        self.options.push(OptionSpec {
            long: long.to_string(),
            short: short.map(str::to_string),
            help: help.to_string(),
        });
    }

    pub fn add_positional(&mut self, name: &str, help: &str, required: bool) {
        self.positionals.push(PositionalSpec {
            name: name.to_string(),
            help: help.to_string(),
            required,
        });
    }

    pub fn add_subcommand(&mut self, spec: CommandSpec) {
        self.subcommands.push(spec);
    }

    fn has_registered_long_help(&self) -> bool {
        self.flags.iter().any(|flag| flag.long == "help")
            || self.options.iter().any(|option| option.long == "help")
    }

    fn has_registered_short_help(&self) -> bool {
        self.flags
            .iter()
            .any(|flag| flag.short.as_deref() == Some("h"))
            || self
                .options
                .iter()
                .any(|option| option.short.as_deref() == Some("h"))
    }

    fn has_registered_help(&self) -> bool {
        self.has_registered_long_help() || self.has_registered_short_help()
    }

    fn usage_tail(&self) -> String {
        let mut parts = Vec::new();
        for positional in &self.positionals {
            if positional.required {
                parts.push(format!("<{}>", positional.name));
            } else {
                parts.push(format!("[{}]", positional.name));
            }
        }
        if !self.subcommands.is_empty() {
            parts.push("<command>".into());
        }
        parts.join(" ")
    }

    pub fn help(&self) -> String {
        let mut out = String::new();
        if !self.description.is_empty() {
            out.push_str(&self.description);
            out.push('\n');
            out.push('\n');
        }
        out.push_str("Usage: ");
        out.push_str(&self.name);
        let tail = self.usage_tail();
        if !tail.is_empty() {
            out.push(' ');
            out.push_str(&tail);
        }
        out.push_str(" [options]\n");
        if !self.subcommands.is_empty() {
            out.push_str("\nCommands:\n");
            let width = self
                .subcommands
                .iter()
                .map(|command| command.name.chars().count())
                .max()
                .unwrap_or(0);
            for command in &self.subcommands {
                out.push_str("  ");
                out.push_str(&command.name);
                let padding = width.saturating_sub(command.name.chars().count());
                for _ in 0..padding {
                    out.push(' ');
                }
                if !command.description.is_empty() {
                    out.push_str("  ");
                    out.push_str(&command.description);
                }
                out.push('\n');
            }
        }
        if !self.positionals.is_empty() {
            out.push_str("\nArguments:\n");
            let width = self
                .positionals
                .iter()
                .map(|positional| positional.name.chars().count() + 2)
                .max()
                .unwrap_or(0);
            for positional in &self.positionals {
                let label = format!("<{}>", positional.name);
                out.push_str("  ");
                out.push_str(&label);
                let padding = width.saturating_sub(label.chars().count());
                for _ in 0..padding {
                    out.push(' ');
                }
                if !positional.help.is_empty() {
                    out.push_str("  ");
                    out.push_str(&positional.help);
                }
                out.push('\n');
            }
        }
        out.push_str("\nOptions:\n");
        let mut entries: Vec<(String, String)> = Vec::new();
        if !self.has_registered_help() {
            entries.push(("-h, --help".into(), "Show this help".into()));
        } else if !self.has_registered_short_help() {
            entries.push(("-h".into(), "Show this help".into()));
        } else if !self.has_registered_long_help() {
            entries.push(("    --help".into(), "Show this help".into()));
        }
        for flag in &self.flags {
            let label = match &flag.short {
                Some(short) => format!("-{short}, --{}", flag.long),
                None => format!("    --{}", flag.long),
            };
            entries.push((label, flag.help.clone()));
        }
        for option in &self.options {
            let label = match &option.short {
                Some(short) => format!("-{short}, --{} <value>", option.long),
                None => format!("    --{} <value>", option.long),
            };
            entries.push((label, option.help.clone()));
        }
        let mut width = 0;
        for (label, _) in &entries {
            width = width.max(label.chars().count());
        }
        for (label, help) in entries {
            out.push_str("  ");
            out.push_str(&label);
            let padding = width.saturating_sub(label.chars().count());
            for _ in 0..padding {
                out.push(' ');
            }
            if !help.is_empty() {
                out.push_str("  ");
                out.push_str(&help);
            }
            out.push('\n');
        }
        out
    }

    pub fn parse(&self, args: &[String]) -> Result<ParsedCommand, String> {
        let mut parsed = ParsedCommand {
            flags: Vec::new(),
            options: Vec::new(),
            positionals: Vec::new(),
            command: None,
            sub: None,
            help: false,
        };
        let mut index = 0usize;
        let mut options_ended = false;
        while index < args.len() {
            let argument = &args[index];
            if !options_ended && argument == "--" {
                options_ended = true;
                index += 1;
                continue;
            }
            let subcommand_start = parsed.positionals.is_empty();
            if !options_ended && argument.starts_with("--") && argument.len() > 2 {
                let body = &argument[2..];
                let (name, inline_value) = match body.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (body, None),
                };
                if name == "help" && !self.has_registered_long_help() {
                    parsed.help = true;
                    return Ok(parsed);
                }
                if self.flags.iter().any(|flag| flag.long == name) {
                    if let Some(value) = inline_value {
                        return Err(format!(
                            "flag `--{name}` does not take a value (found `{value}`)"
                        ));
                    }
                    parsed.flags.push(name.to_string());
                    index += 1;
                    continue;
                }
                if self.options.iter().any(|option| option.long == name) {
                    let value = match inline_value {
                        Some(value) => value.to_string(),
                        None => {
                            index += 1;
                            match args.get(index) {
                                Some(value) => value.clone(),
                                None => {
                                    return Err(format!("option `--{name}` needs a value"));
                                }
                            }
                        }
                    };
                    parsed.options.push((name.to_string(), value));
                    index += 1;
                    continue;
                }
                return Err(format!("unknown option `--{name}`"));
            }
            if !options_ended && argument.starts_with('-') && argument.len() > 1 {
                let body = &argument[1..];
                if body == "h" && !self.has_registered_short_help() {
                    parsed.help = true;
                    return Ok(parsed);
                }
                if self
                    .flags
                    .iter()
                    .any(|flag| flag.short.as_deref() == Some(body))
                {
                    parsed.flags.push(
                        self.flags
                            .iter()
                            .find(|flag| flag.short.as_deref() == Some(body))
                            .map(|flag| flag.long.clone())
                            .unwrap_or_else(|| body.to_string()),
                    );
                    index += 1;
                    continue;
                }
                if let Some(option) = self
                    .options
                    .iter()
                    .find(|option| option.short.as_deref() == Some(body))
                {
                    index += 1;
                    match args.get(index) {
                        Some(value) => {
                            parsed.options.push((option.long.clone(), value.clone()));
                        }
                        None => {
                            return Err(format!("option `-{body}` needs a value"));
                        }
                    }
                    index += 1;
                    continue;
                }
                return Err(format!("unknown option `-{body}`"));
            }
            // Positional value. A registered subcommand name takes precedence
            // over a positional at the first argument, so a command tree can
            // share the parser with ordinary positional arguments.
            if subcommand_start {
                if let Some(subcommand) = self
                    .subcommands
                    .iter()
                    .find(|subcommand| subcommand.name == *argument)
                {
                    let rest = &args[index + 1..];
                    let sub = subcommand
                        .parse(rest)
                        .map_err(|message| format!("{}: {message}", subcommand.name))?;
                    parsed.command = Some(subcommand.name.clone());
                    parsed.help = sub.help;
                    parsed.sub = Some(Box::new(sub));
                    return Ok(parsed);
                }
            }
            if parsed.positionals.len() >= self.positionals.len() {
                let hint = if !self.subcommands.is_empty() && parsed.positionals.is_empty() {
                    let names: Vec<String> = self
                        .subcommands
                        .iter()
                        .map(|subcommand| subcommand.name.clone())
                        .collect();
                    format!("; expected a command: {}", names.join(", "))
                } else {
                    String::new()
                };
                return Err(format!("unexpected argument `{argument}`{hint}"));
            }
            parsed.positionals.push(argument.clone());
            index += 1;
        }
        for (position, spec) in self.positionals.iter().enumerate() {
            if spec.required && position >= parsed.positionals.len() {
                return Err(format!("missing required argument `<{}>`", spec.name));
            }
        }
        Ok(parsed)
    }
}

#[derive(Clone, Debug)]
pub struct ParsedCommand {
    pub flags: Vec<String>,
    pub options: Vec<(String, String)>,
    pub positionals: Vec<String>,
    pub command: Option<String>,
    pub sub: Option<Box<ParsedCommand>>,
    pub help: bool,
}

impl ParsedCommand {
    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|flag| flag == name)
    }

    #[allow(dead_code)]
    pub fn has_flag(&self, name: &str) -> bool {
        self.flag(name)
    }

    pub fn option(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn option_all(&self, name: &str) -> Vec<&str> {
        self.options
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    pub fn positional(&self, index: usize) -> Option<&str> {
        self.positionals.get(index).map(String::as_str)
    }

    pub fn positionals(&self) -> &[String] {
        &self.positionals
    }

    pub fn command(&self) -> Option<&str> {
        self.command.as_deref()
    }

    pub fn subcommand(&self) -> Option<&ParsedCommand> {
        self.sub.as_deref()
    }

    pub fn help(&self) -> bool {
        self.help
    }
}

/// Render a simple aligned text table. Columns are separated by two spaces,
/// missing cells are empty, and trailing spaces are trimmed from each line.
pub fn render_table(headers: &[String], rows: &[Vec<String>]) -> String {
    if headers.is_empty() && rows.is_empty() {
        return String::new();
    }
    let column_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let mut widths = vec![0usize; column_count];
    for (column, cell) in headers.iter().enumerate() {
        widths[column] = widths[column].max(cell.chars().count());
    }
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            widths[column] = widths[column].max(cell.chars().count());
        }
    }
    let mut out = String::new();
    let mut push_row = |cells: &[String]| {
        let mut line = String::new();
        for column in 0..column_count {
            let cell = cells.get(column).map(String::as_str).unwrap_or("");
            line.push_str(cell);
            if column + 1 < column_count {
                let padding = widths[column].saturating_sub(cell.chars().count());
                for _ in 0..padding {
                    line.push(' ');
                }
                line.push_str("  ");
            }
        }
        let trimmed = line.trim_end();
        out.push_str(trimmed);
        out.push('\n');
    };
    if !headers.is_empty() {
        push_row(headers);
    }
    for row in rows {
        push_row(row);
    }
    out
}

/// Render a fixed-width progress bar.
///
/// `done` is clamped to `0..=total`. A non-positive `total` shows 100%.
pub fn progress_bar(label: &str, done: i64, total: i64, width: usize) -> String {
    let (done, total, percent) = if total <= 0 {
        (0i64, 0i64, 100i64)
    } else {
        let clamped = done.clamp(0, total);
        let percent = (clamped as i128 * 100) / total as i128;
        (clamped, total, percent.clamp(0, 100) as i64)
    };
    let filled = if width == 0 {
        0
    } else if total <= 0 {
        width
    } else {
        ((done as i128 * width as i128) / total as i128) as usize
    };
    let filled = filled.min(width);
    let mut bar = String::new();
    for _ in 0..filled {
        bar.push('#');
    }
    for _ in filled..width {
        bar.push('-');
    }
    let mut out = String::new();
    if !label.is_empty() {
        out.push_str(label);
        out.push(' ');
    }
    out.push('[');
    out.push_str(&bar);
    out.push_str(&format!("] {percent}%"));
    if total > 0 {
        out.push_str(&format!(" ({done}/{total})"));
    }
    out
}

/// Render one spinner frame. Frames cycle `|`, `/`, `-`, `\`.
pub fn spinner(frame: i64, label: &str) -> String {
    const FRAMES: [char; 4] = ['|', '/', '-', '\\'];
    let index = frame.rem_euclid(4) as usize;
    let symbol = FRAMES[index];
    if label.is_empty() {
        symbol.to_string()
    } else {
        format!("{symbol} {label}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn sample() -> CommandSpec {
        let mut spec = CommandSpec::new("tool", "does useful work");
        spec.add_flag("verbose", Some("v"), "Show more output");
        spec.add_option("output", Some("o"), "Write to a file");
        spec.add_positional("input", "Input file", true);
        spec.add_positional("extra", "Optional extra", false);
        spec
    }

    #[test]
    fn parses_long_and_short_flags_and_options() {
        let spec = sample();
        let parsed = spec
            .parse(&args(&["--verbose", "--output=out.txt", "in.txt", "more"]))
            .unwrap();
        assert!(parsed.flag("verbose"));
        assert!(parsed.has_flag("verbose"));
        assert!(!parsed.flag("missing"));
        assert_eq!(parsed.option("output"), Some("out.txt"));
        assert_eq!(parsed.positional(0), Some("in.txt"));
        assert_eq!(parsed.positional(1), Some("more"));
        assert_eq!(parsed.positional(2), None);
        assert_eq!(parsed.positionals(), args(&["in.txt", "more"]).as_slice());
        assert_eq!(parsed.command(), None);
        assert!(parsed.subcommand().is_none());
        assert!(!parsed.help());

        let parsed = spec.parse(&args(&["-v", "-o", "x", "in"])).unwrap();
        assert!(parsed.flag("verbose"));
        assert_eq!(parsed.option("output"), Some("x"));
        assert_eq!(parsed.positional(0), Some("in"));
    }

    #[test]
    fn last_option_value_wins_and_all_are_kept() {
        let spec = sample();
        let parsed = spec
            .parse(&args(&["--output", "a", "--output", "b", "in"]))
            .unwrap();
        assert_eq!(parsed.option("output"), Some("b"));
        assert_eq!(parsed.option_all("output"), vec!["a", "b"]);
        assert_eq!(parsed.option("missing"), None);
    }

    #[test]
    fn double_dash_ends_option_parsing() {
        let spec = sample();
        let parsed = spec
            .parse(&args(&["--verbose", "--", "--output", "-x"]))
            .unwrap();
        assert!(parsed.flag("verbose"));
        assert_eq!(parsed.option("output"), None);
        assert_eq!(parsed.positional(0), Some("--output"));
        assert_eq!(parsed.positional(1), Some("-x"));
    }

    #[test]
    fn help_is_recognized_automatically() {
        let spec = sample();
        let parsed = spec.parse(&args(&["--verbose", "--help"])).unwrap();
        assert!(parsed.help());
        let parsed = spec.parse(&args(&["-h"])).unwrap();
        assert!(parsed.help());
        let help = spec.help();
        assert!(help.contains("does useful work"));
        assert!(help.contains("Usage: tool <input> [extra] [options]"));
        assert!(help.contains("-v, --verbose"));
        assert!(help.contains("-o, --output <value>"));
        assert!(help.contains("-h, --help"));
        assert!(help.contains("<input>"));
    }

    #[test]
    fn reports_errors() {
        let spec = sample();
        assert_eq!(
            spec.parse(&args(&["--output"])).unwrap_err(),
            "option `--output` needs a value"
        );
        assert_eq!(
            spec.parse(&args(&["-o"])).unwrap_err(),
            "option `-o` needs a value"
        );
        assert_eq!(
            spec.parse(&args(&["--verbose=1", "in"])).unwrap_err(),
            "flag `--verbose` does not take a value (found `1`)"
        );
        assert_eq!(
            spec.parse(&args(&["--unknown", "in"])).unwrap_err(),
            "unknown option `--unknown`"
        );
        assert_eq!(
            spec.parse(&args(&["-z"])).unwrap_err(),
            "unknown option `-z`"
        );
        assert_eq!(
            spec.parse(&args(&[])).unwrap_err(),
            "missing required argument `<input>`"
        );
        assert_eq!(
            spec.parse(&args(&["a", "b", "c"])).unwrap_err(),
            "unexpected argument `c`"
        );
    }

    #[test]
    fn subcommands_dispatch_and_keep_parent_options() {
        let mut root = CommandSpec::new("git", "version control");
        root.add_flag("quiet", Some("q"), "Quiet mode");
        root.add_option("dir", Some("C"), "Directory");
        let mut commit = CommandSpec::new("commit", "record changes");
        commit.add_flag("amend", None, "Amend the last commit");
        commit.add_option("message", Some("m"), "Commit message");
        commit.add_positional("path", "Path", false);
        root.add_subcommand(commit);

        let parsed = root
            .parse(&args(&[
                "-q", "-C", "repo", "commit", "--amend", "-m", "msg", "file",
            ]))
            .unwrap();
        assert!(parsed.flag("quiet"));
        assert_eq!(parsed.option("dir"), Some("repo"));
        assert_eq!(parsed.command(), Some("commit"));
        let sub = parsed.subcommand().unwrap();
        assert!(sub.flag("amend"));
        assert_eq!(sub.option("message"), Some("msg"));
        assert_eq!(sub.positional(0), Some("file"));

        let error = root.parse(&args(&["commit", "--nope"])).unwrap_err();
        assert_eq!(error, "commit: unknown option `--nope`");
        let error = root.parse(&args(&["push"])).unwrap_err();
        assert_eq!(
            error,
            "unexpected argument `push`; expected a command: commit"
        );
        assert!(root.help().contains("Commands:"));
        assert!(root.help().contains("commit"));
    }

    #[test]
    fn help_in_subcommand_marks_both_levels() {
        let mut root = CommandSpec::new("app", "app");
        let sub = CommandSpec::new("build", "build it");
        root.add_subcommand(sub);
        let parsed = root.parse(&args(&["build", "--help"])).unwrap();
        assert_eq!(parsed.command(), Some("build"));
        assert!(parsed.help());
        assert!(parsed.subcommand().unwrap().help());
    }

    #[test]
    fn registered_help_flag_is_not_auto_help() {
        let mut spec = CommandSpec::new("app", "app");
        spec.add_flag("help", None, "Custom help");
        let parsed = spec.parse(&args(&["--help"])).unwrap();
        assert!(!parsed.help());
        assert!(parsed.flag("help"));
        let parsed = spec.parse(&args(&["-h"])).unwrap();
        assert!(parsed.help());
    }

    #[test]
    fn renders_tables() {
        let headers = vec!["Name".to_string(), "Count".to_string()];
        let rows = vec![
            vec!["alpha".to_string(), "12".to_string()],
            vec!["b".to_string()],
        ];
        let table = render_table(&headers, &rows);
        assert_eq!(table, "Name   Count\nalpha  12\nb\n");
        assert_eq!(render_table(&[], &[]), "");
        let unicode = render_table(&["é".to_string()], &[vec!["ab".to_string()]]);
        assert_eq!(unicode, "é\nab\n");
        let only_rows = render_table(&[], &[vec!["a".to_string(), "b".to_string()]]);
        assert_eq!(only_rows, "a  b\n");
    }

    #[test]
    fn renders_progress_bars() {
        assert_eq!(progress_bar("load", 5, 10, 8), "load [####----] 50% (5/10)");
        assert_eq!(progress_bar("", 0, 4, 4), "[----] 0% (0/4)");
        assert_eq!(progress_bar("x", 99, 10, 4), "x [####] 100% (10/10)");
        assert_eq!(progress_bar("x", -3, 10, 4), "x [----] 0% (0/10)");
        assert_eq!(progress_bar("x", 5, 0, 4), "x [####] 100%");
        assert_eq!(progress_bar("x", 1, 3, 0), "x [] 33% (1/3)");
        assert_eq!(progress_bar("x", 2, 3, 10), "x [######----] 66% (2/3)");
    }

    #[test]
    fn renders_spinner_frames() {
        assert_eq!(spinner(0, "work"), "| work");
        assert_eq!(spinner(1, "work"), "/ work");
        assert_eq!(spinner(2, "work"), "- work");
        assert_eq!(spinner(3, "work"), "\\ work");
        assert_eq!(spinner(4, ""), "|");
        assert_eq!(spinner(-1, "x"), "\\ x");
    }
}
