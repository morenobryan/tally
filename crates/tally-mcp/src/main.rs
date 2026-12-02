//! Entry point: resolve the vault and key, then serve JSON-RPC over stdio.

use std::process::ExitCode;

use tally_mcp::tools::ToolService;
use tally_mcp::{StartupError, audit_path, database_path, open_vault, run_with};
use tally_platform::MacKeychain;

fn main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tally-mcp: {}", error.message);
            eprintln!("  {}", error.hint);
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), StartupError> {
    let path = database_path()?;
    let provider = MacKeychain::tally();
    let store = open_vault(&path, &provider)?;
    let audit = audit_path()?;
    let tools = ToolService::new(&store, audit).with_writer(&path, &provider);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    run_with(stdin.lock(), stdout.lock(), &tools).map_err(|error| {
        StartupError::new(
            format!("tally-mcp could not use stdio: {error}"),
            "Restart the server from your MCP client and check that its stdio pipes are open.",
        )
    })
}
