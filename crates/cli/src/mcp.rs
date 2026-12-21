//! The MCP server for coding agents (ADR-0033). Filled in at stage 5.

use portplane_service::home::Home;
use std::process::ExitCode;

/// Serves MCP over stdio.
pub fn serve(_home: Home) -> Result<ExitCode, String> {
    Err("The MCP server is not built yet".into())
}
