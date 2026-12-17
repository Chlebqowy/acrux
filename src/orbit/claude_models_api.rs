//! Optional Anthropic Models API probe (`GET /v1/models`), matching Orbit mobile's
//! `refreshClaudeApiModels()` in `agy-pocket/bridge/server.mjs`.
//!
//! Only runs when `ANTHROPIC_API_KEY` is present in the environment (a Claude subscription login
//! cannot call `/v1/models`). Results are cached in memory for 6 hours.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::orbit::acp::ModelOption;
use crate::orbit::tls;

const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);
const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const MAX_BODY_BYTES: usize = 512 * 1024;

struct CacheEntry {
    fetched_at: Instant,
    models: Vec<ModelOption>,
}

fn cache() -> &'static Mutex<Option<CacheEntry>> {
    static CACHE: OnceLock<Mutex<Option<CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Returns the cached `/v1/models` list if already populated, without blocking on the network.
pub fn cached_models() -> Vec<ModelOption> {
    cache()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|e| e.models.clone()))
        .unwrap_or_default()
}

/// Probes Anthropic's `GET /v1/models` when `ANTHROPIC_API_KEY` is set in the environment.
/// Silently returns an empty list when no key is configured or the request fails.
pub async fn fetch_if_configured() -> Vec<ModelOption> {
    let api_key = match std::env::var("ANTHROPIC_API_KEY") {
        Ok(k) if !k.trim().is_empty() => k.trim().to_owned(),
        _ => return Vec::new(),
    };

    if let Ok(guard) = cache().lock()
        && let Some(entry) = guard.as_ref()
        && !entry.models.is_empty()
        && entry.fetched_at.elapsed() < CACHE_TTL
    {
        return entry.models.clone();
    }

    let base_url = std::env::var("ANTHROPIC_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());

    match tokio::time::timeout(Duration::from_secs(8), fetch_models(&api_key, &base_url)).await {
        Ok(Ok(models)) if !models.is_empty() => {
            if let Ok(mut guard) = cache().lock() {
                *guard = Some(CacheEntry { fetched_at: Instant::now(), models: models.clone() });
            }
            models
        }
        _ => cached_models(),
    }
}

async fn fetch_models(api_key: &str, base_url: &str) -> Result<Vec<ModelOption>, String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let root = trimmed
        .strip_suffix("/v1/messages")
        .or_else(|| trimmed.strip_suffix("/v1"))
        .unwrap_or(trimmed);
    let url = format!("{root}/v1/models?limit=100");
    let parsed = parse_url(&url)?;

    let tcp = TcpStream::connect((parsed.host.as_str(), parsed.port))
        .await
        .map_err(|e| format!("Could not connect to {}: {e}", parsed.host))?;

    let headers = [
        ("x-api-key", api_key),
        ("anthropic-version", "2023-06-01"),
    ];

    let (status, body) = if parsed.https {
        let connector = TlsConnector::from(tls::public_client_config());
        let server_name = ServerName::try_from(parsed.host.clone())
            .map_err(|_| format!("Invalid host name: {}", parsed.host))?;
        let tls_stream = connector
            .connect(server_name, tcp)
            .await
            .map_err(|e| format!("TLS handshake failed: {e}"))?;
        execute_get(tls_stream, &parsed, &headers).await?
    } else {
        if !tcp.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            return Err("Plaintext HTTP is only allowed on loopback.".into());
        }
        execute_get(tcp, &parsed, &headers).await?
    };

    if !(200..300).contains(&status) {
        return Err(format!("Anthropic /v1/models returned HTTP {status}"));
    }
    parse_anthropic_models_json(&body)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ParsedUrl {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

impl ParsedUrl {
    pub(crate) fn host_header(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let default_port = if self.https { 443 } else { 80 };
        if self.port == default_port {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

pub(crate) fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw.trim();
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("URL must start with https:// (or http:// for localhost).".into());
    };
    let (authority, path_and_query) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_owned()),
        None => (rest, "/".to_owned()),
    };
    if authority.is_empty() {
        return Err("URL is missing a host.".into());
    }
    let (host, port) = if let Some(rest_bracket) = authority.strip_prefix('[') {
        let (h, after) = rest_bracket.split_once(']').ok_or("Invalid IPv6 host.")?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| "Invalid port.")?,
            None if after.is_empty() => if https { 443 } else { 80 },
            None => return Err("Invalid IPv6 host suffix.".into()),
        };
        (h.to_owned(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| "Invalid port.")?;
        (h.to_owned(), port)
    } else {
        (authority.to_owned(), if https { 443 } else { 80 })
    };
    if !https {
        let is_loopback = host.eq_ignore_ascii_case("localhost")
            || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !is_loopback {
            return Err("Remote endpoints must use https://.".into());
        }
    }
    Ok(ParsedUrl { https, host, port, path_and_query })
}

pub(crate) async fn execute_get<S>(
    mut stream: S,
    parsed: &ParsedUrl,
    headers: &[(&str, &str)],
) -> Result<(u16, String), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let host_header = parsed.host_header();
    let mut head = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n",
        parsed.path_and_query, host_header
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).await.map_err(|e| e.to_string())?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Malformed HTTP status: {}", status_line.trim()))?;

    let mut chunked = false;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.map_err(|e| e.to_string())?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("transfer-encoding")
            && v.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
    }

    let body = read_body_limited(&mut reader, chunked, MAX_BODY_BYTES).await;
    Ok((status, body))
}

async fn read_body_limited<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    chunked: bool,
    limit: usize,
) -> String {
    let mut out = Vec::new();
    if chunked {
        while out.len() < limit {
            let mut size_line = String::new();
            if reader.read_line(&mut size_line).await.unwrap_or(0) == 0 {
                break;
            }
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let Ok(size) = usize::from_str_radix(hex, 16) else { break };
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size.min(limit.saturating_sub(out.len()))];
            if reader.read_exact(&mut chunk).await.is_err() {
                break;
            }
            out.extend_from_slice(&chunk);
            if size > chunk.len() {
                break;
            }
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
        }
    } else {
        let mut buf = [0u8; 4096];
        while out.len() < limit {
            let n = reader.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            let take = n.min(limit - out.len());
            out.extend_from_slice(&buf[..take]);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn parse_anthropic_models_json(body: &str) -> Result<Vec<ModelOption>, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| "Invalid JSON from /v1/models".to_owned())?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("data").and_then(Value::as_array) {
        for item in arr {
            let Some(id) = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            let name = item
                .get("display_name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            out.push(ModelOption {
                id: id.to_owned(),
                name: name.to_owned(),
                description: "Models API".to_owned(),
                efforts: Vec::new(),
                restricted: false,
                images: None,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anthropic_models_response() {
        let body = r#"{"data":[{"id":"claude-sonnet-5-5","display_name":"Claude Sonnet 5.5"},{"id":"claude-custom-preview"}]}"#;
        let models = parse_anthropic_models_json(body).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "claude-sonnet-5-5");
        assert_eq!(models[0].name, "Claude Sonnet 5.5");
        assert_eq!(models[0].description, "Models API");
        assert_eq!(models[1].id, "claude-custom-preview");
        assert_eq!(models[1].name, "claude-custom-preview");
    }

    #[test]
    fn ipv6_host_header_keeps_brackets_and_nondefault_port() {
        let parsed = parse_url("http://[::1]:8080/v1/models").unwrap();
        assert_eq!(parsed.host, "::1");
        assert_eq!(parsed.host_header(), "[::1]:8080");
        assert_eq!(parse_url("https://[::1]/").unwrap().host_header(), "[::1]");
        assert!(parse_url("http://[::1]oops/").is_err());
    }

    #[test]
    fn parse_url_rejects_remote_plaintext() {
        assert!(parse_url("http://api.anthropic.com/v1/models").is_err());
        let local = parse_url("http://127.0.0.1:8080/v1/models").unwrap();
        assert!(!local.https);
        assert_eq!(local.port, 8080);
        let tls = parse_url("https://api.anthropic.com/v1/models?limit=100").unwrap();
        assert!(tls.https);
        assert_eq!(tls.host, "api.anthropic.com");
        assert_eq!(tls.port, 443);
        assert_eq!(tls.path_and_query, "/v1/models?limit=100");
    }
}
