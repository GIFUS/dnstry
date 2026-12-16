use std::cmp::Ordering;

use clap::ValueEnum;

use crate::endpoint::Protocol;
use crate::probe::{ServerResult, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortKey {
    #[value(alias = "speed")]
    Avg,
    Min,
    Max,
    Loss,
    Status,
    #[value(alias = "proto")]
    Protocol,
    Name,
    Endpoint,
    Config,
}

pub fn sort_results(results: &mut [ServerResult], key: SortKey) {
    if key == SortKey::Config {
        return;
    }

    results.sort_by(|left, right| compare(left, right, key));
}

fn compare(left: &ServerResult, right: &ServerResult, key: SortKey) -> Ordering {
    let primary = match key {
        SortKey::Avg => compare_latency(latency(left, SortKey::Avg), latency(right, SortKey::Avg)),
        SortKey::Min => compare_latency(latency(left, SortKey::Min), latency(right, SortKey::Min)),
        SortKey::Max => compare_latency(latency(left, SortKey::Max), latency(right, SortKey::Max)),
        SortKey::Loss => left.loss_pct.total_cmp(&right.loss_pct),
        SortKey::Status => status_rank(left.status).cmp(&status_rank(right.status)),
        SortKey::Protocol => protocol_rank(left.protocol).cmp(&protocol_rank(right.protocol)),
        SortKey::Name => lowercase(&left.name).cmp(&lowercase(&right.name)),
        SortKey::Endpoint => lowercase(&left.uri).cmp(&lowercase(&right.uri)),
        SortKey::Config => Ordering::Equal,
    };

    if primary != Ordering::Equal {
        return primary;
    }

    if key != SortKey::Avg {
        let avg = compare_latency(latency(left, SortKey::Avg), latency(right, SortKey::Avg));
        if avg != Ordering::Equal {
            return avg;
        }
    }

    lowercase(&left.name).cmp(&lowercase(&right.name))
}

fn latency(result: &ServerResult, key: SortKey) -> Option<f64> {
    let stats = result.latency_ms.as_ref()?;
    Some(match key {
        SortKey::Min => stats.min,
        SortKey::Max => stats.max,
        _ => stats.avg,
    })
}

fn compare_latency(left: Option<f64>, right: Option<f64>) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => left.total_cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn status_rank(status: Status) -> u8 {
    match status {
        Status::Ok => 0,
        Status::Degraded => 1,
        Status::Fail => 2,
    }
}

fn protocol_rank(protocol: Protocol) -> u8 {
    match protocol {
        Protocol::Udp => 0,
        Protocol::Tcp => 1,
        Protocol::Dot => 2,
        Protocol::Doh => 3,
        Protocol::Doq => 4,
    }
}

fn lowercase(value: &str) -> String {
    value.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::stats::Stats;

    fn sample(
        name: &str,
        protocol: Protocol,
        status: Status,
        avg: Option<f64>,
        loss: f64,
    ) -> ServerResult {
        ServerResult {
            name: name.to_string(),
            protocol,
            uri: format!("{}://{name}", protocol.as_str()),
            endpoint: String::new(),
            ip: None,
            port: 0,
            server_name: None,
            response_ips: Vec::new(),
            probe_ips: Vec::new(),
            status,
            sent: 1,
            received: usize::from(avg.is_some()),
            ok: usize::from(status == Status::Ok),
            loss_pct: loss,
            latency_ms: avg.map(|avg| Stats {
                min: avg,
                avg,
                max: avg,
                p95: avg,
            }),
            warmup_ms: None,
            probes_ms: Vec::new(),
            rcodes: BTreeMap::new(),
            errors: Vec::new(),
        }
    }

    fn names(results: &[ServerResult]) -> Vec<&str> {
        results.iter().map(|result| result.name.as_str()).collect()
    }

    #[test]
    fn sorts_by_avg_and_keeps_missing_last() {
        let mut results = vec![
            sample("slow", Protocol::Udp, Status::Ok, Some(30.0), 0.0),
            sample("fast", Protocol::Udp, Status::Ok, Some(10.0), 0.0),
            sample("dead", Protocol::Udp, Status::Fail, None, 100.0),
        ];

        sort_results(&mut results, SortKey::Avg);
        assert_eq!(names(&results), ["fast", "slow", "dead"]);
    }

    #[test]
    fn sorts_by_status() {
        let mut results = vec![
            sample("fail", Protocol::Udp, Status::Fail, None, 100.0),
            sample("degraded", Protocol::Udp, Status::Degraded, Some(5.0), 0.0),
            sample("ok", Protocol::Udp, Status::Ok, Some(50.0), 0.0),
        ];

        sort_results(&mut results, SortKey::Status);
        assert_eq!(names(&results), ["ok", "degraded", "fail"]);
    }

    #[test]
    fn sorts_protocols_in_documented_order() {
        let mut results = vec![
            sample("doq", Protocol::Doq, Status::Ok, Some(1.0), 0.0),
            sample("udp", Protocol::Udp, Status::Ok, Some(1.0), 0.0),
            sample("dot", Protocol::Dot, Status::Ok, Some(1.0), 0.0),
        ];

        sort_results(&mut results, SortKey::Protocol);
        assert_eq!(names(&results), ["udp", "dot", "doq"]);
    }

    #[test]
    fn sorts_loss_ascending() {
        let mut results = vec![
            sample("some", Protocol::Udp, Status::Degraded, Some(1.0), 20.0),
            sample("none", Protocol::Udp, Status::Ok, Some(1.0), 0.0),
            sample("all", Protocol::Udp, Status::Fail, None, 100.0),
        ];

        sort_results(&mut results, SortKey::Loss);
        assert_eq!(names(&results), ["none", "some", "all"]);
    }

    #[test]
    fn config_order_is_preserved() {
        let mut results = vec![
            sample("third", Protocol::Udp, Status::Ok, Some(30.0), 0.0),
            sample("first", Protocol::Udp, Status::Ok, Some(10.0), 0.0),
            sample("second", Protocol::Udp, Status::Ok, Some(20.0), 0.0),
        ];

        sort_results(&mut results, SortKey::Config);
        assert_eq!(names(&results), ["third", "first", "second"]);
    }
}
