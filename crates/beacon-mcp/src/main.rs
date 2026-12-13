//! Beacon MCP stdio server entry point.

use std::path::PathBuf;
use std::process::ExitCode;

use beacon_mcp::{McpServer, run_stdio};
use beacon_project::{Project, ProjectSettings};

fn main() -> ExitCode {
    let argument = std::env::args().nth(1);
    if matches!(argument.as_deref(), Some("--help" | "-h")) {
        println!("Usage: beacon-mcp [project.json]");
        println!("Set BEACON_PROJECT to choose a project when no path is supplied.");
        return ExitCode::SUCCESS;
    }
    let path = argument
        .filter(|argument| !argument.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("BEACON_PROJECT")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        });
    let server = match path {
        Some(path) => match McpServer::open(&path) {
            Ok(server) => server,
            Err(error) => {
                eprintln!("beacon-mcp: failed to open {}: {error}", path.display());
                return ExitCode::FAILURE;
            },
        },
        None => match Project::new("Untitled", ProjectSettings::default()) {
            Ok(project) => McpServer::new(project),
            Err(error) => {
                eprintln!("beacon-mcp: failed to create project: {error}");
                return ExitCode::FAILURE;
            },
        },
    };
    match run_stdio(server) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("beacon-mcp: stdio error: {error}");
            ExitCode::FAILURE
        },
    }
}
