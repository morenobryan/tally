//! Entry point: resolve the vault and key, then serve JSON-RPC over stdio.

use std::process::ExitCode;

use tally_mcp::{StartupError, database_path, open_vault, run};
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
    let store = open_vault(&path, &MacKeychain::tally())?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    run(stdin.lock(), stdout.lock(), &store).map_err(|error| {
        StartupError::new(
            format!("tally-mcp could not use stdio: {error}"),
            "Restart the server from your MCP client and check that its stdio pipes are open.",
        )
    })
}
