use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::sort::SortKey;

#[derive(Debug, Parser)]
#[command(
    name = "dnstry",
    version,
    about = "Check DNS server availability and latency"
)]
pub struct Cli {
    /// Path to dnstry.toml (default: next to the dnstry executable)
    #[arg(value_name = "CONFIG")]
    pub config: Option<PathBuf>,

    /// Domain to query (overrides `query` from the config)
    #[arg(short = 'q', long, value_name = "DOMAIN", alias = "domain")]
    pub query: Option<String>,

    /// Sort output by key
    #[arg(long, value_enum, default_value = "avg")]
    pub sort: SortKey,

    /// Save JSON report to FILE (default: dnstry-report.json)
    #[arg(
        long,
        value_name = "FILE",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "dnstry-report.json"
    )]
    pub json: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a sample dnstry.toml next to the executable
    Init,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_without_value_uses_default_path() {
        let cli = Cli::try_parse_from(["dnstry", "--json"]).unwrap();
        assert_eq!(cli.json, Some(PathBuf::from("dnstry-report.json")));
        assert!(cli.config.is_none());
    }

    #[test]
    fn json_accepts_explicit_path_with_equals() {
        let cli = Cli::try_parse_from(["dnstry", "--json=reports/out.json", "cfg.toml"]).unwrap();
        assert_eq!(cli.json, Some(PathBuf::from("reports/out.json")));
        assert_eq!(cli.config, Some(PathBuf::from("cfg.toml")));
    }

    #[test]
    fn json_does_not_consume_positional_config() {
        let cli = Cli::try_parse_from(["dnstry", "--json", "cfg.toml"]).unwrap();
        assert_eq!(cli.json, Some(PathBuf::from("dnstry-report.json")));
        assert_eq!(cli.config, Some(PathBuf::from("cfg.toml")));
    }
}
