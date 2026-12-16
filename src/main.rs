mod cli;
mod config;
mod endpoint;
mod init;
mod output;
mod probe;
mod sort;
mod stats;

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;

use crate::cli::{Cli, Command};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("dnstry: {err:#}");
            ExitCode::from(2)
        }
    }
}

async fn run() -> Result<ExitCode> {
    let cli = Cli::parse();

    if matches!(cli.command, Some(Command::Init)) {
        init::run()?;
        return Ok(ExitCode::SUCCESS);
    }

    let config_path = match cli.config {
        Some(path) => path,
        None => match discover_or_prompt(cli.json.is_some())? {
            Some(path) => path,
            None => return Ok(ExitCode::from(2)),
        },
    };

    let config = config::load(&config_path)?;
    let options = config.check_options(cli.query.as_deref())?;
    let servers = config.parse_servers()?;

    eprintln!(
        "Checking {} server(s) for {} from {}",
        servers.len(),
        options.query,
        config_path.display()
    );

    probe::run(servers, options, cli.json, cli.sort).await
}

fn discover_or_prompt(json: bool) -> Result<Option<PathBuf>> {
    let default = config::default_path()?;
    if default.is_file() {
        return Ok(Some(default));
    }

    if !json && io::stdin().is_terminal() {
        eprintln!("Config not found: {}", default.display());
        eprint!("Path to config (Enter to exit): ");
        io::stderr().flush().context("cannot write prompt")?;

        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .context("cannot read config path")?;
        let line = line.trim();
        if line.is_empty() {
            eprintln!("Create one: dnstry init");
            return Ok(None);
        }
        return Ok(Some(PathBuf::from(line)));
    }

    eprintln!("Config not found: {}", default.display());
    eprintln!("Specify it explicitly: dnstry <config>");
    eprintln!("Or create one: dnstry init");
    Ok(None)
}
