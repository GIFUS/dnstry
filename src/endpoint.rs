use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use url::{Host, Url};

use crate::config::IpVersion;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Udp,
    Tcp,
    Dot,
    Doh,
    Doq,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Udp => "udp",
            Self::Tcp => "tcp",
            Self::Dot => "dot",
            Self::Doh => "doh",
            Self::Doq => "doq",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Udp => "UDP",
            Self::Tcp => "TCP",
            Self::Dot => "DoT",
            Self::Doh => "DoH",
            Self::Doq => "DoQ",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Udp | Self::Tcp => 53,
            Self::Dot | Self::Doq => 853,
            Self::Doh => 443,
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct ServerSpec {
    pub name: String,
    pub protocol: Protocol,
    pub uri: String,
    pub host: String,
    pub port: u16,
    pub server_name: Option<Arc<str>>,
    pub path: Option<Arc<str>>,
    pub ip_override: Option<IpAddr>,
}

impl ServerSpec {
    pub async fn resolve(&self, ip_version: IpVersion) -> Result<IpAddr> {
        if let Some(ip) = self.ip_override {
            return Ok(ip);
        }

        if let Ok(ip) = self.host.parse::<IpAddr>() {
            return Ok(ip);
        }

        let addresses = tokio::net::lookup_host((self.host.as_str(), self.port))
            .await
            .with_context(|| format!("cannot resolve {}", self.host))?;

        let mut ipv4 = None;
        let mut ipv6 = None;

        for address in addresses {
            match address.ip() {
                IpAddr::V4(ip) if ipv4.is_none() => ipv4 = Some(IpAddr::V4(ip)),
                IpAddr::V6(ip) if ipv6.is_none() => ipv6 = Some(IpAddr::V6(ip)),
                _ => {}
            }
        }

        let selected = match ip_version {
            IpVersion::Auto => ipv4.or(ipv6),
            IpVersion::Ipv4 => ipv4,
            IpVersion::Ipv6 => ipv6,
        };

        let label = match ip_version {
            IpVersion::Auto => "usable",
            IpVersion::Ipv4 => "IPv4",
            IpVersion::Ipv6 => "IPv6",
        };

        selected.with_context(|| format!("no {label} address found for {}", self.host))
    }
}

pub fn parse(raw: &str) -> Result<ServerSpec> {
    let uri = raw.trim();
    if uri.is_empty() {
        bail!("empty server URI");
    }

    let url = Url::parse(uri).with_context(|| "expected a URI such as udp://1.1.1.1")?;

    if !url.username().is_empty() || url.password().is_some() {
        bail!("credentials in server URIs are not supported");
    }

    let protocol = match url.scheme() {
        "udp" => Protocol::Udp,
        "tcp" => Protocol::Tcp,
        "tls" | "dot" => Protocol::Dot,
        "https" | "doh" => Protocol::Doh,
        "quic" | "doq" => Protocol::Doq,
        other => bail!("unsupported protocol scheme: {other}"),
    };

    let port = url.port().unwrap_or_else(|| protocol.default_port());
    if port == 0 {
        bail!("port must be greater than zero");
    }

    if protocol != Protocol::Doh && url.query().is_some() {
        bail!("query parameters are only supported for DoH URIs");
    }

    if !matches!(protocol, Protocol::Dot | Protocol::Doq) && url.fragment().is_some() {
        bail!("fragments are only supported for DoT and DoQ URIs");
    }

    let host = match url.host() {
        Some(Host::Domain(domain)) => domain.to_string(),
        Some(Host::Ipv4(ip)) => ip.to_string(),
        Some(Host::Ipv6(ip)) => ip.to_string(),
        None => bail!("missing host"),
    };

    let ip_override = url
        .query_pairs()
        .find(|(key, _)| key == "ip")
        .map(|(_, value)| value.parse::<IpAddr>())
        .transpose()
        .context("invalid `ip` query parameter")?;

    let server_name = match protocol {
        Protocol::Dot | Protocol::Doq => {
            let fragment = url
                .fragment()
                .filter(|value| !value.is_empty())
                .map(Arc::<str>::from);

            match fragment {
                Some(name) => Some(name),
                None if host.parse::<IpAddr>().is_err() => Some(Arc::from(host.as_str())),
                None => bail!("missing `#server_name` for {protocol} endpoint"),
            }
        }
        Protocol::Doh => Some(Arc::from(host.as_str())),
        Protocol::Udp | Protocol::Tcp => None,
    };

    let path = if protocol == Protocol::Doh {
        let path = url.path();
        let path = if path.is_empty() || path == "/" {
            "/dns-query"
        } else {
            path
        };

        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in url.query_pairs() {
            if key != "ip" {
                serializer.append_pair(&key, &value);
            }
        }
        let query = serializer.finish();

        Some(Arc::from(if query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{query}")
        }))
    } else {
        None
    };

    let name = format!("{} {}", protocol.label(), host);

    Ok(ServerSpec {
        name,
        protocol,
        uri: uri.to_string(),
        host,
        port,
        server_name,
        path,
        ip_override,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_udp() {
        let server = parse("udp://1.1.1.1").unwrap();
        assert_eq!(server.protocol, Protocol::Udp);
        assert_eq!(server.host, "1.1.1.1");
        assert_eq!(server.port, 53);
        assert!(server.server_name.is_none());
    }

    #[test]
    fn parses_dot_with_server_name() {
        let server = parse("tls://1.1.1.1:853#one.one.one.one").unwrap();
        assert_eq!(server.protocol, Protocol::Dot);
        assert_eq!(server.port, 853);
        assert_eq!(server.server_name.as_deref(), Some("one.one.one.one"));
    }

    #[test]
    fn parses_doh_with_ip_override() {
        let server = parse("https://dns.google/dns-query?ip=8.8.8.8").unwrap();
        assert_eq!(server.protocol, Protocol::Doh);
        assert_eq!(server.server_name.as_deref(), Some("dns.google"));
        assert_eq!(server.path.as_deref(), Some("/dns-query"));
        assert_eq!(server.ip_override, Some("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn defaults_doh_path() {
        let server = parse("https://dns.google").unwrap();
        assert_eq!(server.path.as_deref(), Some("/dns-query"));
    }

    #[test]
    fn requires_dot_server_name_for_ip() {
        assert!(parse("tls://1.1.1.1").is_err());
    }

    #[test]
    fn rejects_unknown_scheme() {
        assert!(parse("ftp://1.1.1.1").is_err());
    }

    #[test]
    fn rejects_port_zero() {
        assert!(parse("udp://1.1.1.1:0").is_err());
    }

    #[test]
    fn rejects_credentials() {
        assert!(parse("tls://user:pass@1.1.1.1#one.one.one.one").is_err());
    }

    #[test]
    fn rejects_query_for_non_doh() {
        assert!(parse("udp://1.1.1.1?foo=bar").is_err());
    }

    #[test]
    fn rejects_fragment_for_non_dot_or_doq() {
        assert!(parse("https://dns.google/dns-query#fragment").is_err());
    }

    #[test]
    fn preserves_doh_query_parameters() {
        let server =
            parse("https://dns.google/dns-query?ip=8.8.8.8&ct=application%2Fdns-message").unwrap();
        assert_eq!(server.ip_override, Some("8.8.8.8".parse().unwrap()));
        assert_eq!(
            server.path.as_deref(),
            Some("/dns-query?ct=application%2Fdns-message")
        );
    }
}
