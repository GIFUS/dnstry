use std::fs;
use std::io::{self, IsTerminal};
use std::path::Path;

use anyhow::{Context, Result};
use comfy_table::presets::UTF8_FULL_CONDENSED;
use comfy_table::{Cell, Color, ContentArrangement, Table};
use serde::Serialize;

use crate::config::CheckOptions;
use crate::probe::{ServerResult, Status};

pub fn print_table(results: &[ServerResult]) {
    let use_color = io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();

    let mut table = Table::new();
    table.load_style(UTF8_FULL_CONDENSED);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(vec![
        "SERVER", "PROTO", "ENDPOINT", "STATUS", "LOSS", "MIN", "AVG", "MAX",
    ]);

    for result in results {
        table.add_row(vec![
            Cell::new(&result.name),
            Cell::new(result.protocol.as_str()),
            Cell::new(&result.uri),
            status_cell(result.status, use_color),
            Cell::new(format_loss(result.loss_pct)),
            Cell::new(format_ms(result.latency_ms.as_ref().map(|stats| stats.min))),
            Cell::new(format_ms(result.latency_ms.as_ref().map(|stats| stats.avg))),
            Cell::new(format_ms(result.latency_ms.as_ref().map(|stats| stats.max))),
        ]);
    }

    println!("{table}");

    let reachable = results.iter().filter(|result| result.received > 0).count();
    print!("Reachable: {}/{}", reachable, results.len());

    if let Some((name, avg)) = results
        .iter()
        .filter(|result| result.status == Status::Ok)
        .filter_map(|result| {
            result
                .latency_ms
                .as_ref()
                .map(|stats| (result.name.as_str(), stats.avg))
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
    {
        print!(" | Fastest: {} ({avg:.1} ms)", name);
    }

    println!();

    let failures: Vec<&ServerResult> = results
        .iter()
        .filter(|result| result.status == Status::Fail)
        .collect();

    if !failures.is_empty() {
        println!();
        println!("Failures:");
        for result in failures {
            let reason = result
                .errors
                .last()
                .map(String::as_str)
                .unwrap_or("no response");
            println!("  {}: {reason}", result.name);
        }
    }
}

pub fn write_json(path: &Path, options: &CheckOptions, results: &[ServerResult]) -> Result<()> {
    #[derive(Serialize)]
    struct Report<'a> {
        query: String,
        record_type: String,
        servers: &'a [ServerResult],
    }

    let report = Report {
        query: options.query.to_string(),
        record_type: options.record_type.to_string(),
        servers: results,
    };

    let json = serde_json::to_string_pretty(&report)?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }

    fs::write(path, format!("{json}\n"))
        .with_context(|| format!("cannot write JSON report {}", path.display()))?;
    Ok(())
}

fn status_cell(status: Status, use_color: bool) -> Cell {
    let cell = Cell::new(status.as_str());
    if !use_color {
        return cell;
    }

    match status {
        Status::Ok => cell.fg(Color::Green),
        Status::Degraded => cell.fg(Color::Yellow),
        Status::Fail => cell.fg(Color::Red),
    }
}

fn format_loss(loss: f64) -> String {
    format!("{loss:.0}%")
}

fn format_ms(value: Option<f64>) -> String {
    value
        .map(|value| format!("{value:.1}"))
        .unwrap_or_else(|| "-".to_string())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hickory_resolver::proto::rr::{Name, RecordType};

    use super::*;
    use crate::config::IpVersion;

    #[test]
    fn writes_json_report() {
        let path =
            std::env::temp_dir().join(format!("dnstry-report-test-{}.json", std::process::id()));
        let options = CheckOptions {
            query: Name::from_ascii("example.com.").unwrap(),
            record_type: RecordType::A,
            count: 1,
            warmup: 0,
            timeout: Duration::from_secs(1),
            concurrency: 1,
            ip_version: IpVersion::Auto,
            insecure: false,
        };

        write_json(&path, &options, &[]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"query\": \"example.com.\""));
        assert!(text.contains("\"servers\": []"));
        assert!(text.ends_with('\n'));
        let _ = std::fs::remove_file(path);
    }
}
