use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use hickory_resolver::proto::rr::{Name, RecordType};
use serde::Deserialize;

use crate::endpoint::{self, ServerSpec};

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub query: String,
    pub record_type: String,
    pub count: usize,
    pub warmup: usize,
    #[serde(with = "humantime_serde")]
    pub timeout: Duration,
    pub concurrency: usize,
    pub ip_version: IpVersion,
    pub insecure: bool,
    pub servers: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            query: "example.com.".to_string(),
            record_type: "A".to_string(),
            count: 5,
            warmup: 1,
            timeout: Duration::from_secs(2),
            concurrency: 8,
            ip_version: IpVersion::Auto,
            insecure: false,
            servers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IpVersion {
    #[default]
    Auto,
    Ipv4,
    Ipv6,
}

#[derive(Debug, Clone)]
pub struct CheckOptions {
    pub query: Name,
    pub record_type: RecordType,
    pub count: usize,
    pub warmup: usize,
    pub timeout: Duration,
    pub concurrency: usize,
    pub ip_version: IpVersion,
    pub insecure: bool,
}

pub fn default_path() -> Result<PathBuf> {
    let executable = std::env::current_exe().context("cannot determine executable path")?;
    let directory = executable
        .parent()
        .context("executable has no parent directory")?;
    Ok(directory.join("dnstry.toml"))
}

pub fn load(path: &Path) -> Result<Config> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("cannot read config {}", path.display()))?;
    let config: Config =
        toml::from_str(&raw).with_context(|| format!("invalid config {}", path.display()))?;
    config.validate()?;
    Ok(config)
}

fn parse_query(raw: &str) -> Result<Name> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("`query` must not be empty");
    }

    let mut normalized = trimmed.to_string();
    if !normalized.ends_with('.') {
        normalized.push('.');
    }

    Name::from_utf8(&normalized).with_context(|| format!("invalid query name: {trimmed}"))
}

impl Config {
    fn validate(&self) -> Result<()> {
        if self.servers.is_empty() {
            bail!("`servers` must contain at least one URI");
        }
        if self.count == 0 {
            bail!("`count` must be greater than zero");
        }
        if self.concurrency == 0 {
            bail!("`concurrency` must be greater than zero");
        }
        if self.timeout.is_zero() {
            bail!("`timeout` must be greater than zero");
        }
        Ok(())
    }

    pub fn check_options(&self, query_override: Option<&str>) -> Result<CheckOptions> {
        let query = match query_override {
            Some(query) => parse_query(query)?,
            None => parse_query(&self.query)?,
        };
        let record_type = self.record_type.trim().to_ascii_uppercase();
        let record_type = RecordType::from_str(&record_type)
            .with_context(|| format!("invalid record type: {}", self.record_type.trim()))?;

        Ok(CheckOptions {
            query,
            record_type,
            count: self.count,
            warmup: self.warmup,
            timeout: self.timeout,
            concurrency: self.concurrency,
            ip_version: self.ip_version,
            insecure: self.insecure,
        })
    }

    pub fn parse_servers(&self) -> Result<Vec<ServerSpec>> {
        self.servers
            .iter()
            .enumerate()
            .map(|(index, raw)| {
                endpoint::parse(raw).with_context(|| format!("invalid servers[{index}]"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_applied() {
        let config: Config = toml::from_str(r#"servers = ["udp://1.1.1.1"]"#).unwrap();
        assert_eq!(config.query, "example.com.");
        assert_eq!(config.count, 5);
        assert_eq!(config.timeout, Duration::from_secs(2));
        assert_eq!(config.concurrency, 8);
        assert_eq!(config.servers.len(), 1);
    }

    #[test]
    fn timeout_is_human_readable() {
        let config: Config =
            toml::from_str("timeout = \"3s\"\nservers = [\"udp://1.1.1.1\"]").unwrap();
        assert_eq!(config.timeout, Duration::from_secs(3));
    }

    #[test]
    fn empty_servers_are_rejected() {
        let config: Config = toml::from_str("").unwrap();
        assert!(config.validate().is_err());
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let result = toml::from_str::<Config>("unknown = true\nservers = [\"udp://1.1.1.1\"]");
        assert!(result.is_err());
    }

    #[test]
    fn query_is_normalized_to_fqdn() {
        let name = parse_query("example.org").unwrap();
        assert!(name.is_fqdn());
        assert_eq!(name.to_string(), "example.org.");
    }

    #[test]
    fn empty_query_is_rejected() {
        assert!(parse_query("   ").is_err());
    }

    #[test]
    fn cli_query_overrides_invalid_config_query() {
        let config: Config = toml::from_str("query = \"\"\nservers = [\"udp://1.1.1.1\"]").unwrap();
        let options = config.check_options(Some("example.org")).unwrap();
        assert_eq!(options.query.to_string(), "example.org.");
    }
}
