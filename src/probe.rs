use std::collections::BTreeMap;
use std::io::{self, IsTerminal};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use hickory_resolver::config::{
    ConnectionConfig, NameServerConfig, ResolveHosts, ResolverConfig, ResolverOpts,
};
use hickory_resolver::lookup::Lookup;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::net::{DnsError, NetError};
use hickory_resolver::{Resolver, TlsConfig};
use indicatif::{ProgressBar, ProgressStyle};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;

use crate::config::CheckOptions;
use crate::endpoint::{Protocol, ServerSpec};
use crate::output;
use crate::sort::{self, SortKey};
use crate::stats::{Stats, round3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Degraded,
    Fail,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Degraded => "DEGRADED",
            Self::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerResult {
    pub name: String,
    pub protocol: Protocol,
    pub uri: String,
    pub endpoint: String,
    pub ip: Option<IpAddr>,
    pub port: u16,
    pub server_name: Option<String>,
    pub response_ips: Vec<IpAddr>,
    pub probe_ips: Vec<Vec<IpAddr>>,
    pub status: Status,
    pub sent: usize,
    pub received: usize,
    pub ok: usize,
    pub loss_pct: f64,
    pub latency_ms: Option<Stats>,
    pub warmup_ms: Option<f64>,
    pub probes_ms: Vec<f64>,
    pub rcodes: BTreeMap<String, usize>,
    pub errors: Vec<String>,
}

enum ProbeError {
    Response(String),
    NoRecords(String),
    Transport(String),
}

impl ServerResult {
    fn new(server: &ServerSpec) -> Self {
        Self {
            name: server.name.clone(),
            protocol: server.protocol,
            uri: server.uri.clone(),
            endpoint: server.uri.clone(),
            ip: None,
            port: server.port,
            server_name: server.server_name.as_ref().map(|name| name.to_string()),
            response_ips: Vec::new(),
            probe_ips: Vec::new(),
            status: Status::Fail,
            sent: 0,
            received: 0,
            ok: 0,
            loss_pct: 100.0,
            latency_ms: None,
            warmup_ms: None,
            probes_ms: Vec::new(),
            rcodes: BTreeMap::new(),
            errors: Vec::new(),
        }
    }

    fn finish(&mut self) {
        self.latency_ms = Stats::from_samples(&self.probes_ms);

        self.loss_pct = if self.sent == 0 {
            100.0
        } else {
            ((self.sent - self.received) as f64 / self.sent as f64) * 100.0
        };
        self.loss_pct = round3(self.loss_pct);

        self.status = if self.received == 0 {
            Status::Fail
        } else if self.ok == self.sent {
            Status::Ok
        } else {
            Status::Degraded
        };

        self.probes_ms = self.probes_ms.iter().copied().map(round3).collect();
        self.warmup_ms = self.warmup_ms.map(round3);
    }
}

pub async fn run(
    servers: Vec<ServerSpec>,
    options: CheckOptions,
    json_path: Option<PathBuf>,
    sort: SortKey,
) -> Result<ExitCode> {
    if servers.is_empty() {
        bail!("no servers configured");
    }

    let json_path = match json_path {
        Some(path) => Some(absolute_path(path)?),
        None => None,
    };

    let show_progress = io::stderr().is_terminal();
    let progress = if show_progress {
        let progress = ProgressBar::new(servers.len() as u64);
        let template = if std::env::var_os("NO_COLOR").is_none() {
            "{spinner:.green} {msg} [{pos}/{len}]"
        } else {
            "{spinner} {msg} [{pos}/{len}]"
        };
        progress.set_style(
            ProgressStyle::with_template(template)
                .expect("valid progress template")
                .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏ "),
        );
        progress.set_message("Checking DNS servers");
        progress.enable_steady_tick(Duration::from_millis(100));
        Some(progress)
    } else {
        None
    };

    let concurrency = options.concurrency.max(1);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let retry_limit = concurrency
        .saturating_mul(options.count.max(1))
        .saturating_sub(concurrency)
        .max(1);
    let retry_semaphore = Arc::new(Semaphore::new(retry_limit));
    let mut tasks = JoinSet::new();

    for (index, server) in servers.into_iter().enumerate() {
        let semaphore = Arc::clone(&semaphore);
        let retry_semaphore = Arc::clone(&retry_semaphore);
        let options = options.clone();
        tasks.spawn(async move {
            (
                index,
                probe(server, options, semaphore, retry_semaphore).await,
            )
        });
    }

    let mut results = Vec::new();
    let mut task_error = false;

    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok((index, result)) => results.push((index, result)),
            Err(err) => {
                task_error = true;
                eprintln!("dnstry: probe task failed: {err}");
            }
        }

        if let Some(progress) = &progress {
            progress.inc(1);
        }
    }

    if let Some(progress) = &progress {
        progress.finish_and_clear();
    }

    results.sort_by_key(|(index, _)| *index);
    let mut results: Vec<ServerResult> = results.into_iter().map(|(_, result)| result).collect();
    sort::sort_results(&mut results, sort);

    if let Some(path) = json_path {
        output::write_json(&path, &options, &results)?;

        let reachable = results.iter().filter(|result| result.received > 0).count();
        println!(
            "JSON saved to {} | Reachable: {}/{}",
            display_path(&path),
            reachable,
            results.len()
        );
    } else {
        output::print_table(&results);
    }

    let any_bad = task_error || results.iter().any(|result| result.status != Status::Ok);
    Ok(if any_bad {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

async fn probe(
    server: ServerSpec,
    options: CheckOptions,
    semaphore: Arc<Semaphore>,
    retry_semaphore: Arc<Semaphore>,
) -> ServerResult {
    let mut result = ServerResult::new(&server);
    let mut permit = Some(acquire_permit(&semaphore).await);

    let ip = match tokio::time::timeout(options.timeout, server.resolve(options.ip_version)).await {
        Ok(Ok(ip)) => ip,
        Ok(Err(err)) => {
            result.errors.push(format!("resolve: {err:#}"));
            result.finish();
            return result;
        }
        Err(_) => {
            result.errors.push("resolve: timeout".to_string());
            result.finish();
            return result;
        }
    };

    result.ip = Some(ip);
    result.endpoint = SocketAddr::new(ip, server.port).to_string();

    let resolver = match build_resolver(&server, ip, &options) {
        Ok(resolver) => resolver,
        Err(err) => {
            result.errors.push(format!("resolver: {err:#}"));
            result.finish();
            return result;
        }
    };

    let mut force_parallel = false;

    for _ in 0..options.warmup {
        let (outcome, latency) = measured_query(&semaphore, &mut permit, &resolver, &options).await;
        result.warmup_ms = Some(latency);

        if let Err(ProbeError::Transport(err)) = outcome {
            push_unique(&mut result.errors, format!("warmup: {err}"));
            force_parallel = true;
            break;
        }
    }

    if force_parallel {
        for (_, outcome, latency) in
            parallel_count(options.count, &resolver, &retry_semaphore, &options).await
        {
            record_probe(&mut result, outcome, latency);
        }
    } else {
        let mut index = 0;
        while index < options.count {
            let (outcome, latency) =
                measured_query(&semaphore, &mut permit, &resolver, &options).await;
            let transport_failure = record_probe(&mut result, outcome, latency);
            index += 1;

            if transport_failure && index < options.count {
                let remaining = options.count - index;
                for (_, outcome, latency) in
                    parallel_count(remaining, &resolver, &retry_semaphore, &options).await
                {
                    record_probe(&mut result, outcome, latency);
                }
                break;
            }
        }
    }

    result.finish();
    result
}

fn record_probe(
    result: &mut ServerResult,
    outcome: Result<Vec<IpAddr>, ProbeError>,
    latency: f64,
) -> bool {
    let transport_failure = matches!(&outcome, Err(ProbeError::Transport(_)));
    result.sent += 1;

    match outcome {
        Ok(ips) => {
            result.received += 1;
            result.ok += 1;
            result.probes_ms.push(latency);
            for ip in &ips {
                if !result.response_ips.contains(ip) {
                    result.response_ips.push(*ip);
                }
            }
            result.probe_ips.push(ips);
            *result.rcodes.entry("NOERROR".to_string()).or_insert(0) += 1;
        }
        Err(ProbeError::Response(code)) => {
            result.received += 1;
            result.probes_ms.push(latency);
            result.probe_ips.push(Vec::new());
            *result.rcodes.entry(code).or_insert(0) += 1;
        }
        Err(ProbeError::NoRecords(code)) => {
            result.received += 1;
            result.probes_ms.push(latency);
            result.probe_ips.push(Vec::new());
            *result
                .rcodes
                .entry(format!("{code} (no records)"))
                .or_insert(0) += 1;
        }
        Err(ProbeError::Transport(err)) => {
            result.probe_ips.push(Vec::new());
            push_unique(&mut result.errors, err);
        }
    }

    transport_failure
}

async fn parallel_count(
    count: usize,
    resolver: &Resolver<TokioRuntimeProvider>,
    semaphore: &Arc<Semaphore>,
    options: &CheckOptions,
) -> Vec<(usize, Result<Vec<IpAddr>, ProbeError>, f64)> {
    let mut tasks = JoinSet::new();

    for index in 0..count {
        let resolver = resolver.clone();
        let semaphore = Arc::clone(semaphore);
        let options = options.clone();
        tasks.spawn(async move {
            let mut permit = None;
            let (outcome, latency) =
                measured_query(&semaphore, &mut permit, &resolver, &options).await;
            (index, outcome, latency)
        });
    }

    let mut results = Vec::with_capacity(count);
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok(item) => results.push(item),
            Err(err) => results.push((
                usize::MAX,
                Err(ProbeError::Transport(format!("probe task failed: {err}"))),
                0.0,
            )),
        }
    }

    results.sort_by_key(|(index, _, _)| *index);
    results
}

async fn acquire_permit(semaphore: &Arc<Semaphore>) -> OwnedSemaphorePermit {
    Arc::clone(semaphore)
        .acquire_owned()
        .await
        .expect("semaphore closed")
}

async fn measured_query(
    semaphore: &Arc<Semaphore>,
    permit: &mut Option<OwnedSemaphorePermit>,
    resolver: &Resolver<TokioRuntimeProvider>,
    options: &CheckOptions,
) -> (Result<Vec<IpAddr>, ProbeError>, f64) {
    if permit.is_none() {
        *permit = Some(acquire_permit(semaphore).await);
    }

    let started = Instant::now();
    let outcome = query_once(resolver, options).await;
    let latency = elapsed_ms(started);
    *permit = None;

    (outcome, latency)
}

async fn query_once(
    resolver: &Resolver<TokioRuntimeProvider>,
    options: &CheckOptions,
) -> Result<Vec<IpAddr>, ProbeError> {
    let query = resolver.lookup(options.query.clone(), options.record_type);

    match tokio::time::timeout(options.timeout, query).await {
        Err(_) => Err(ProbeError::Transport("timeout".to_string())),
        Ok(Ok(lookup)) => Ok(extract_answer_ips(&lookup)),
        Ok(Err(err)) => Err(classify(err)),
    }
}

fn extract_answer_ips(lookup: &Lookup) -> Vec<IpAddr> {
    let mut ips = Vec::new();

    for record in lookup.answers() {
        if let Some(ip) = record.data.ip_addr()
            && !ips.contains(&ip)
        {
            ips.push(ip);
        }
    }

    ips
}

fn classify(err: NetError) -> ProbeError {
    match &err {
        NetError::Dns(DnsError::ResponseCode(code)) => ProbeError::Response(code.to_string()),
        NetError::Dns(DnsError::NoRecordsFound(no_records)) => {
            ProbeError::NoRecords(no_records.response_code.to_string())
        }
        _ => ProbeError::Transport(short_error(&err)),
    }
}

fn short_error(err: &NetError) -> String {
    match err {
        NetError::Timeout => "timeout".to_string(),
        NetError::Io(io) => match io.kind() {
            io::ErrorKind::ConnectionRefused => "connection refused".to_string(),
            io::ErrorKind::TimedOut => "timeout".to_string(),
            _ => format!("io: {io}"),
        },
        _ => err.to_string(),
    }
}

fn build_resolver(
    server: &ServerSpec,
    ip: IpAddr,
    options: &CheckOptions,
) -> Result<Resolver<TokioRuntimeProvider>> {
    let mut connection = match server.protocol {
        Protocol::Udp => ConnectionConfig::udp(),
        Protocol::Tcp => ConnectionConfig::tcp(),
        Protocol::Dot => ConnectionConfig::tls(
            server
                .server_name
                .clone()
                .context("DoT endpoint requires #server_name")?,
        ),
        Protocol::Doh => ConnectionConfig::https(
            server
                .server_name
                .clone()
                .context("DoH endpoint requires a hostname")?,
            server.path.clone(),
        ),
        Protocol::Doq => ConnectionConfig::quic(
            server
                .server_name
                .clone()
                .context("DoQ endpoint requires #server_name")?,
        ),
    };

    connection.port = server.port;

    let name_server = NameServerConfig::new(ip, true, vec![connection]);
    let resolver_config = ResolverConfig::from_name_servers(vec![name_server]);

    let mut resolver_options = ResolverOpts::default();
    resolver_options.timeout = options.timeout;
    resolver_options.attempts = 1;
    resolver_options.cache_size = 0;
    resolver_options.num_concurrent_reqs = 1;
    resolver_options.max_active_requests = options.count.max(1);
    resolver_options.use_hosts_file = ResolveHosts::Never;
    resolver_options.os_port_selection = true;

    let mut builder =
        Resolver::builder_with_config(resolver_config, TokioRuntimeProvider::default());
    *builder.options_mut() = resolver_options;

    if options.insecure {
        let mut tls = TlsConfig::new().context("cannot initialize TLS")?;
        tls.insecure_skip_verify();
        builder = builder.with_tls_config(tls.config);
    }

    builder.build().context("cannot create DNS resolver")
}

fn display_path(path: &Path) -> String {
    let path = path.display().to_string();
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path
    }
}

fn absolute_path(path: PathBuf) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        bail!("JSON output path must not be empty");
    }

    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()
            .context("cannot determine current directory")?
            .join(path))
    }
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use hickory_resolver::lookup::Lookup;
    use hickory_resolver::proto::op::Query;
    use hickory_resolver::proto::rr::rdata::{A, AAAA};
    use hickory_resolver::proto::rr::{Name, RData, Record, RecordType};

    use super::*;
    use crate::endpoint::{Protocol, ServerSpec};

    fn test_server() -> ServerSpec {
        ServerSpec {
            name: "UDP 1.1.1.1".to_string(),
            protocol: Protocol::Udp,
            uri: "udp://1.1.1.1".to_string(),
            host: "1.1.1.1".to_string(),
            port: 53,
            server_name: None,
            path: None,
            ip_override: None,
        }
    }

    #[test]
    fn extracts_unique_answer_ips_in_order() {
        let name = Name::from_ascii("example.com.").unwrap();
        let query = Query::query(name.clone(), RecordType::A);
        let ipv4 = Ipv4Addr::new(93, 184, 216, 34);
        let ipv6 = Ipv6Addr::LOCALHOST;
        let records = vec![
            Record::from_rdata(name.clone(), 60, RData::A(A(ipv4))),
            Record::from_rdata(name.clone(), 60, RData::AAAA(AAAA(ipv6))),
            Record::from_rdata(name.clone(), 60, RData::A(A(ipv4))),
        ];
        let lookup = Lookup::new_with_max_ttl(query, records);

        assert_eq!(
            extract_answer_ips(&lookup),
            vec![IpAddr::V4(ipv4), IpAddr::V6(ipv6)]
        );
    }

    #[test]
    fn serializes_response_and_probe_ips() {
        let ip = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
        let mut result = ServerResult::new(&test_server());
        result.response_ips = vec![ip];
        result.probe_ips = vec![vec![ip], Vec::new()];

        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["response_ips"], serde_json::json!(["1.1.1.1"]));
        assert_eq!(json["probe_ips"], serde_json::json!([["1.1.1.1"], []]));
    }

    #[test]
    fn records_probe_outcomes() {
        let ip = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
        let mut result = ServerResult::new(&test_server());

        assert!(!record_probe(&mut result, Ok(vec![ip]), 1.0));
        assert!(!record_probe(
            &mut result,
            Err(ProbeError::Response("SERVFAIL".to_string())),
            2.0
        ));
        assert!(!record_probe(
            &mut result,
            Err(ProbeError::NoRecords("NXDOMAIN".to_string())),
            3.0
        ));
        assert!(record_probe(
            &mut result,
            Err(ProbeError::Transport("timeout".to_string())),
            4.0
        ));

        assert_eq!(result.sent, 4);
        assert_eq!(result.received, 3);
        assert_eq!(result.ok, 1);
        assert_eq!(result.response_ips, vec![ip]);
        assert_eq!(result.probe_ips.len(), 4);
        assert_eq!(result.rcodes.get("NOERROR"), Some(&1));
        assert_eq!(result.rcodes.get("SERVFAIL"), Some(&1));
        assert_eq!(result.rcodes.get("NXDOMAIN (no records)"), Some(&1));
        assert_eq!(result.errors, vec!["timeout"]);
    }
}
