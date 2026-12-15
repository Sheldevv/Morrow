//! Zed extension for Morrow.
//!
//! The extension starts the language server that ships with the `morrow`
//! toolchain (`morrow lsp`). Syntax highlighting, brackets, indentation and the
//! outline come from the tree-sitter grammar and the queries copied into
//! `languages/morrow/`.

use zed_extension_api as zed;

struct MorrowExtension;

impl zed::Extension for MorrowExtension {
    fn new() -> Self {
        MorrowExtension
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let command = worktree.which("morrow").ok_or_else(|| {
            "`morrow` was not found on PATH. Install the Morrow toolchain, add the directory that \
             contains the `morrow` binary to PATH, and restart the language server."
                .to_string()
        })?;
        Ok(zed::Command {
            command,
            args: vec!["lsp".to_string()],
            env: worktree.shell_env(),
        })
    }
}

zed::register_extension!(MorrowExtension);
