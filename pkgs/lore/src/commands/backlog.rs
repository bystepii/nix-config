use std::env;
use std::path::PathBuf;
use std::process::{self, Command};

use crate::context::Context;
use crate::error::{Error, Result};
use crate::model::BUNDLE_MARKER;

pub(crate) fn cmd_backlog(ctx: &Context, args: &[String]) -> Result<()> {
    // Backlog's own help and version must work with no bundle and no hub.
    let info = matches!(
        args.first().map(String::as_str),
        Some("-h" | "--help" | "-v" | "--version")
    );
    let mut command = Command::new("backlog");
    command.args(args);
    if !info {
        let bundle = bundle(ctx)?;
        // Inherited stdio keeps `backlog browser` attached to the terminal.
        command.current_dir(&bundle).env("BACKLOG_CWD", &bundle);
    }
    let status = command
        .status()
        .map_err(|e| Error::msg(format!("cannot run backlog (is it on PATH?): {e}")))?;
    process::exit(status.code().unwrap_or(1));
}

fn bundle(ctx: &Context) -> Result<PathBuf> {
    let cwd = env::current_dir().map_err(|e| Error::msg(format!("cwd: {e}")))?;
    if let Some(located) = ctx.locate_bundle(&cwd)? {
        return Ok(located.path);
    }
    let hub = ctx.hub();
    if !hub.is_dir() {
        return Err(Error::msg(format!(
            "no hub at {}; run lore init",
            hub.display()
        )));
    }
    if !hub.join(BUNDLE_MARKER).is_file() {
        return Err(Error::msg(format!(
            "hub at {} is not initialized (no {BUNDLE_MARKER}); run lore init",
            hub.display()
        )));
    }
    Ok(hub.to_path_buf())
}
