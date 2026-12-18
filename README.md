 <div align="center">

# dnstry

A cross-platform DNS benchmarking and availability checker.

Measure DNS server latency, packet loss, and reliability across standard and encrypted DNS protocols.

<p>
  <img src="https://img.shields.io/badge/language-Rust-CE422B?style=for-the-badge&logo=rust&logoColor=white" alt="Language">
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-blue?style=for-the-badge" alt="Platform">
  <img src="https://img.shields.io/badge/protocols-DNS%20%7C%20DoT%20%7C%20DoH%20%7C%20DoQ-5B5BD6?style=for-the-badge" alt="Protocols">
</p>

<p>
  <a href="https://github.com/GIFUS/dnstry/blob/master/LICENSE">
    <img src="https://img.shields.io/github/license/GIFUS/dnstry?style=flat-square" alt="License">
  </a>
  <a href="https://github.com/GIFUS/dnstry/stargazers">
    <img src="https://img.shields.io/github/stars/GIFUS/dnstry?style=flat-square" alt="Stars">
  </a>
  <a href="https://github.com/GIFUS/dnstry/releases">
    <img src="https://img.shields.io/github/v/release/GIFUS/dnstry?style=flat-square&label=release" alt="Latest Release">
  </a>
</p>

<p>
  <a href="#installation">Installation</a>
  ·
  <a href="#quick-start">Quick start</a>
  ·
  <a href="#configuration">Configuration</a>
  ·
  <a href="https://github.com/GIFUS/dnstry/releases">Download</a>
</p>

</div>

---

## Features

`dnstry` is a cross-platform command-line tool for checking DNS server availability and measuring response latency.

It supports plain DNS and all common encrypted DNS transports:

- DNS over UDP
- DNS over TCP
- DNS over TLS (DoT)
- DNS over HTTPS (DoH)
- DNS over QUIC (DoQ)

The tool sends real DNS queries, reports packet loss, and calculates latency statistics (`min`, `avg`, `max`, and `p95` in JSON).

Results can be printed as a table or saved as a JSON report.

## Requirements

- Rust
- Windows, Linux, or macOS

No OpenSSL installation is required; TLS is provided by `rustls`.

## Installation

Build from source:

```sh
cargo build --release
```

The binary is written to `target/release/dnstry` (`dnstry.exe` on Windows).

Install from a local checkout:

```sh
cargo install --path .
```

## Quick Start

Create a sample configuration next to the executable:

```sh
dnstry init
```

Run the checks:

```sh
dnstry
```

If `dnstry.toml` is not found next to the executable, `dnstry` asks for a configuration path when running in an interactive terminal. In non-interactive mode it prints instructions instead of waiting for input.

Use an explicit configuration file:

```sh
dnstry path/to/dnstry.toml
```

## Configuration

The default configuration file is `dnstry.toml` next to the executable. All settings are optional except the server list.

See [`dnstry.example.toml`](dnstry.example.toml) for a complete example.

### Example configuration

```toml
query = "example.com."
record_type = "A"
count = 5
warmup = 1
timeout = "2s" # per request; also bounds endpoint hostname resolution
concurrency = 8 # maximum concurrent normal DNS operations
ip_version = "auto" # auto | ipv4 | ipv6
# insecure = false

servers = [
  "udp://1.1.1.1",
  "tcp://1.1.1.1",
  "tls://1.1.1.1#one.one.one.one",
  "https://cloudflare-dns.com/dns-query?ip=1.1.1.1",
  "https://dns.google/dns-query",
  "quic://94.140.14.14#dns.adguard-dns.com",
]
```

### Settings

| Setting | Default | Description |
| --- | --- | --- |
| `query` | `example.com.` | Domain name to query. A trailing dot is added when missing. |
| `record_type` | `A` | DNS record type. `A` and `AAAA` produce response IP addresses. |
| `count` | `5` | Number of measured requests per server. |
| `warmup` | `1` | Untimed requests used to establish encrypted connections. |
| `timeout` | `2s` | Per-request timeout and endpoint hostname resolution timeout. Supports human-readable values such as `500ms` or `3s`. |
| `concurrency` | `8` | Maximum number of concurrent normal DNS operations (endpoint resolution and requests). Retry fan-out uses a separate pool with a total cap of `concurrency × count`. |
| `ip_version` | `auto` | Address family for endpoint hostname resolution: `auto`, `ipv4`, or `ipv6`. `auto` prefers IPv4. |
| `insecure` | `false` | Disables TLS certificate verification. Use only for diagnostics. |
| `servers` | required | List of DNS server URIs. |

Requests for responsive servers run sequentially, preserving normal latency
and loss measurements. After a transport failure (timeout, connection error,
or similar), the remaining measured requests for that server run in parallel,
each with the configured timeout, using a separate retry pool. All attempts
are still counted in loss, status, and `probe_ips`, while the total number of
in-flight requests remains bounded by `concurrency × count`.

### Server URIs

| Scheme | Protocol | Default port |
| --- | --- | --- |
| `udp://` | DNS over UDP | 53 |
| `tcp://` | DNS over TCP | 53 |
| `tls://` or `dot://` | DNS over TLS | 853 |
| `https://` or `doh://` | DNS over HTTPS | 443 |
| `quic://` or `doq://` | DNS over QUIC | 853 |

**Examples:**

```text
udp://1.1.1.1
tcp://8.8.8.8:53
tls://1.1.1.1:853#one.one.one.one
https://dns.google/dns-query
https://cloudflare-dns.com/dns-query?ip=1.1.1.1
quic://94.140.14.14:853#dns.adguard-dns.com
```

**Notes:**

- DoT and DoQ require a TLS server name after `#` when the address is an IP.
- DoH uses the URL host as the TLS server name.
- `?ip=` is supported only for DoH and pins the connection IP without changing the TLS server name. Other DoH query parameters are preserved.
- Query parameters are not supported for UDP, TCP, DoT, or DoQ URIs.
- Credentials in server URIs are not supported.

## Command-line Usage

```text
dnstry [OPTIONS] [CONFIG] [COMMAND]
```

### Options

| Option | Description |
| --- | --- |
| `[CONFIG]` | Path to the configuration file. Defaults to `dnstry.toml` next to the executable. |
| `-q, --query <DOMAIN>` | Overrides `query` from the configuration. |
| `--sort <KEY>` | Sorts table and JSON output. Defaults to `avg`. |
| `--json[=<FILE>]` | Saves a JSON report to a file. Defaults to `dnstry-report.json`. |
| `-h, --help` | Prints help. |
| `-V, --version` | Prints the version. |

### Sort Keys

| Key | Order |
| --- | --- |
| `avg` / `speed` | Average latency, fastest first |
| `min` | Minimum latency, fastest first |
| `max` | Maximum latency, fastest first |
| `loss` | Packet loss, lowest first |
| `status` | `OK`, then `DEGRADED`, then `FAIL` |
| `protocol` / `proto` | UDP, TCP, DoT, DoH, DoQ |
| `name` | Server name |
| `endpoint` | Server URI |
| `config` | Original order from the configuration file |

### Examples

```sh
dnstry --query example.org --sort protocol
dnstry --sort loss
dnstry --json
dnstry --json=reports/result.json
```

`--json` writes the report to a file and does not print JSON to standard output. The console shows progress and the report path:

```text
JSON saved to /work/dnstry-report.json | Reachable: 5/6
```

Progress and diagnostics are written to standard error. The final summary and table are written to standard output.

## JSON Report

The report contains the query settings and one object per server:

```json
{
  "query": "example.com.",
  "record_type": "A",
  "servers": [
    {
      "name": "DoH dns.google",
      "protocol": "doh",
      "uri": "https://dns.google/dns-query",
      "endpoint": "8.8.8.8:443",
      "ip": "8.8.8.8",
      "port": 443,
      "server_name": "dns.google",
      "response_ips": ["93.184.216.34"],
      "probe_ips": [["93.184.216.34"], ["93.184.216.34"]],
      "status": "ok",
      "sent": 2,
      "received": 2,
      "ok": 2,
      "loss_pct": 0.0,
      "latency_ms": {
        "min": 8.1,
        "avg": 9.2,
        "max": 10.3,
        "p95": 10.3
      },
      "warmup_ms": 21.4,
      "probes_ms": [8.1, 10.3],
      "rcodes": { "NOERROR": 2 },
      "errors": []
    }
  ]
}
```

### Field Notes

- `ip` and `port` identify the DNS server endpoint.
- `response_ips` contains unique IP addresses from successful DNS `answer` sections.
- `probe_ips` contains one entry per measured request. Failed requests and responses without `A`/`AAAA` records produce an empty array.
- `probes_ms` contains latencies for responses only, so it can be shorter than `probe_ips` when requests fail.
- `status` is `ok`, `degraded`, or `fail`.

## Statuses

- `OK` — every measured request returned a successful `NOERROR` lookup.
- `DEGRADED` — the server responded, but at least one request timed out, failed, or returned an error RCODE; `loss_pct` may still be `0%`.
- `FAIL` — no valid DNS response: all measured requests timed out or failed at transport/resolve level.
- `TIMEOUT` — not a status; a request received no response within `timeout`, counted in `loss_pct` and `errors`.

## Exit Codes

| Code | Meaning |
| --- | --- |
| `0` | Every checked server finished with status `OK` |
| `1` | At least one server was degraded or failed |
| `2` | Invalid arguments, configuration, or JSON output path |

## Security and Limitations

- TLS certificate verification is enabled by default. Setting `insecure = true` disables verification and should only be used for diagnostics.
- Hostnames for DoH/DoT/DoQ endpoints are resolved through the system DNS resolver. Use explicit IP addresses or `?ip=` for DoH when bootstrap resolution is undesirable.
- DoQ is blocked on some networks and firewalls. A failed DoQ check does not necessarily mean the server is down.
- `dnstry init` writes the configuration next to the executable. That directory may be read-only after a system-wide installation; pass an explicit configuration path in that case.

## Development

Run the following commands to validate and build the project:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --locked
```

The GitHub Actions workflow runs formatting, Clippy, tests, and a release build on Linux, Windows, and macOS.

---