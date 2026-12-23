//! Direct HTTPS streaming client for Anthropic, OpenAI, Google Gemini, Moonshot Kimi and
//! OpenAI-compatible APIs, with the user's own key. The wire code is copied from Orbit mobile
//! (`agy-pocket/core/orbit-proto/src/direct_api.rs`). Keys and request headers are never logged.

use rustls::pki_types::ServerName;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::orbit::claude_models_api::{ParsedUrl, execute_get, parse_url};
use crate::orbit::tls;
use crate::ui::tos::ApiProvider;

impl ApiProvider {
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Gemini => "https://generativelanguage.googleapis.com",
            Self::Anthropic => "https://api.anthropic.com",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Kimi => "https://api.moonshot.ai/v1",
            Self::Custom => "",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::Gemini => "gemini-4-neon",
            Self::Anthropic => "claude-sonnet-5-6",
            Self::OpenAi => "gpt-6.2-sol",
            Self::Kimi => "kimi-k3.1-pro",
            Self::Custom => "",
        }
    }

    /// Suggested models for the model picker when using a direct API: `(id, name)`.
    pub fn preset_models(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Gemini => &[
                ("gemini-4-neon", "Gemini Neon"),
                ("gemini-helium", "Gemini Helium"),
                ("gemini-3-pro", "Gemini 3 Pro"),
                ("gemini-3-flash", "Gemini 3 Flash"),
            ],
            Self::Anthropic => &[
                ("claude-sonnet-5-6", "Claude Sonnet 5.6"),
                ("claude-opus-5-6", "Claude Opus 5.6"),
                ("claude-haiku-5-5", "Claude Haiku 5.5"),
                ("claude-fable-5-2", "Claude Fable 5.2"),
                ("claude-mythos-5-2", "Claude Mythos 5.2 (verified organizations only)"),
                ("claude-opus-5-5", "Claude Opus 5.5"),
                ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
                ("claude-fable-5-1", "Claude Fable 5.1"),
                ("claude-fable-5", "Claude Fable 5"),
                ("claude-opus-5", "Claude Opus 5"),
                ("claude-sonnet-5", "Claude Sonnet 5"),
                ("claude-opus-4-8", "Claude Opus 4.8"),
                ("claude-opus-4-7", "Claude Opus 4.7"),
                ("claude-opus-4-6", "Claude Opus 4.6"),
                ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
                ("claude-haiku-4-5-20251001", "Claude Haiku 4.5"),
            ],
            Self::OpenAi => &[
                ("gpt-6.2-sol", "GPT-6.2 Sol"),
                ("gpt-6.2-astra", "GPT-6.2 Astra"),
                ("gpt-6.1-terra", "GPT-6.1 Terra"),
            ],
            Self::Custom => &[],
            Self::Kimi => &[
                ("kimi-k3.1-pro", "Kimi K3.1 Pro"),
                ("kimi-k3.1-pro-highspeed", "Kimi K3.1 Pro Highspeed"),
                ("kimi-k3", "Kimi K3"),
            ],
        }
    }
}

/// One message of the conversation: `role` is `user` or `assistant`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiMessage {
    pub role: String,
    pub text: String,
}

#[derive(Clone)]
pub struct ApiRequest {
    pub provider: ApiProvider,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub messages: Vec<ApiMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiEvent {
    AgentChunk(String),
    ThoughtChunk(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

const MAX_CHUNK: usize = 4 * 1024 * 1024;

/// Refuses remote plaintext, and anything that could break out of a header or the request line.
pub fn validate_url(url: &str) -> Result<(), String> {
    clean(url)?;
    parse_url(url).map(|_| ())
}

fn clean(value: &str) -> Result<(), String> {
    if value.trim().chars().any(|c| c.is_control() || c == ' ') {
        return Err("The API key, model and URL can't contain spaces or line breaks.".into());
    }
    Ok(())
}

/// Takes the key out of a provider's error text, in case it echoes it.
fn scrub(message: String, key: &str) -> String {
    let key = key.trim();
    if key.len() < 4 { message } else { message.replace(key, "***") }
}

/// Lists the models an endpoint offers: `(id, name)`. Also the key test.
pub async fn fetch_models(
    provider: ApiProvider,
    api_key: &str,
    base_url: &str,
) -> Result<Vec<(String, String)>, String> {
    let work = async {
        clean(api_key)?;
        clean(base_url)?;
        let (url, headers) = build_models_url_and_headers(provider, api_key, base_url)?;
        let parsed = parse_url(&url)?;
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (status, body) = match connect(&parsed).await? {
            Conn::Tls(stream) => execute_get(stream, &parsed, &headers).await?,
            Conn::Plain(stream) => execute_get(stream, &parsed, &headers).await?,
        };
        if !(200..300).contains(&status) {
            return Err(extract_api_error(status, &body));
        }
        parse_models_json(provider, &body)
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), work)
        .await
        .unwrap_or_else(|_| Err("The provider didn't answer in time.".into()))
        .map_err(|e| scrub(e, api_key))
}

/// A `GET` of a public HTTPS address answered with JSON, with the direct APIs' client. Sends only
/// what a browser would: no key, nothing about the user.
pub async fn get_public_json(url: &str) -> Result<serde_json::Value, String> {
    let work = async {
        let parsed = parse_url(url)?;
        if !parsed.https {
            return Err("Only HTTPS addresses.".into());
        }
        let headers = [("User-Agent", "Acrux")];
        let (status, body) = match connect(&parsed).await? {
            Conn::Tls(stream) => execute_get(stream, &parsed, &headers).await?,
            Conn::Plain(stream) => execute_get(stream, &parsed, &headers).await?,
        };
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        serde_json::from_str(&body).map_err(|e| e.to_string())
    };
    tokio::time::timeout(std::time::Duration::from_secs(8), work)
        .await
        .unwrap_or_else(|_| Err("No answer in time.".into()))
}

/// A `GET` of an HTTPS address with extra headers answered with JSON, using the direct APIs'
/// client. Header values must be free of control characters.
pub(crate) async fn get_json_with_headers(url: &str, headers: &[(&str, &str)]) -> Result<Value, String> {
    if headers.iter().any(|(_, v)| v.chars().any(char::is_control)) {
        return Err("Invalid header value.".into());
    }
    let work = async {
        let parsed = parse_url(url)?;
        if !parsed.https {
            return Err("Only HTTPS addresses.".into());
        }
        let (status, body) = match connect(&parsed).await? {
            Conn::Tls(stream) => execute_get(stream, &parsed, headers).await?,
            Conn::Plain(stream) => execute_get(stream, &parsed, headers).await?,
        };
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        serde_json::from_str(&body).map_err(|e| e.to_string())
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), work)
        .await
        .unwrap_or_else(|_| Err("No answer in time.".into()))
}

enum Conn {
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
    Plain(TcpStream),
}

async fn connect(parsed: &ParsedUrl) -> Result<Conn, String> {
    let tcp = TcpStream::connect((parsed.host.as_str(), parsed.port))
        .await
        .map_err(|e| format!("Could not connect to {}: {e}", parsed.host))?;
    if !parsed.https {
        if !tcp.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            return Err("Plaintext HTTP is only allowed on loopback.".into());
        }
        return Ok(Conn::Plain(tcp));
    }
    let server_name = ServerName::try_from(parsed.host.clone())
        .map_err(|_| format!("Invalid host name: {}", parsed.host))?;
    let stream = TlsConnector::from(tls::public_client_config())
        .connect(server_name, tcp)
        .await
        .map_err(|e| format!("TLS handshake failed: {e}"))?;
    Ok(Conn::Tls(Box::new(stream)))
}

fn build_models_url_and_headers(
    provider: ApiProvider,
    api_key: &str,
    base_url: &str,
) -> Result<(String, Vec<(String, String)>), String> {
    let base = if base_url.trim().is_empty() {
        provider.default_base_url()
    } else {
        base_url.trim()
    }
    .trim_end_matches('/');
    if base.is_empty() {
        return Err("Enter a Base URL first.".into());
    }
    let key = api_key.trim();
    if key.is_empty() && provider != ApiProvider::Custom {
        return Err(format!("Enter your {} key first.", provider.label()));
    }
    match provider {
        ApiProvider::Anthropic => {
            let root = base.strip_suffix("/v1/messages").or_else(|| base.strip_suffix("/v1")).unwrap_or(base);
            Ok((
                format!("{root}/v1/models?limit=100"),
                vec![
                    ("x-api-key".into(), key.to_owned()),
                    ("anthropic-version".into(), "2023-06-01".into()),
                ],
            ))
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            let root = base.strip_suffix("/chat/completions").unwrap_or(base);
            let mut headers = Vec::new();
            if !key.is_empty() {
                headers.push(("Authorization".into(), format!("Bearer {key}")));
            }
            Ok((format!("{root}/models"), headers))
        }
        ApiProvider::Gemini => Ok((
            format!("{base}/v1beta/models?pageSize=100"),
            vec![("x-goog-api-key".into(), key.to_owned())],
        )),
    }
}

fn parse_models_json(provider: ApiProvider, body: &str) -> Result<Vec<(String, String)>, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| "Provider returned invalid JSON.".to_owned())?;
    let mut out = Vec::new();
    match provider {
        ApiProvider::Anthropic => {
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
                    out.push((id.to_owned(), name.to_owned()));
                }
            }
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            if let Some(arr) = v.get("data").and_then(Value::as_array) {
                for item in arr {
                    let Some(id) = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    out.push((id.to_owned(), id.to_owned()));
                }
            }
            out.sort();
        }
        ApiProvider::Gemini => {
            if let Some(arr) = v.get("models").and_then(Value::as_array) {
                for item in arr {
                    let supports_gen = item
                        .get("supportedGenerationMethods")
                        .and_then(Value::as_array)
                        .is_none_or(|m| m.iter().any(|v| v.as_str() == Some("generateContent")));
                    if !supports_gen {
                        continue;
                    }
                    let Some(raw) = item.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let id = raw.strip_prefix("models/").unwrap_or(raw);
                    let name = item
                        .get("displayName")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id);
                    out.push((id.to_owned(), name.to_owned()));
                }
            }
        }
    }
    Ok(out)
}

struct BuiltHttp {
    url: String,
    headers: Vec<(String, String)>,
    body: String,
}

fn build_http_request(req: &ApiRequest) -> Result<BuiltHttp, String> {
    let model = if req.model.trim().is_empty() {
        req.provider.default_model()
    } else {
        req.model.trim()
    };
    if model.is_empty() {
        return Err("Set a model ID in Settings > Accounts before chatting.".into());
    }
    let base = if req.base_url.trim().is_empty() {
        req.provider.default_base_url()
    } else {
        req.base_url.trim()
    }
    .trim_end_matches('/');
    if base.is_empty() {
        return Err("Set an API Base URL in Settings > Accounts.".into());
    }
    let key = req.api_key.trim();
    if key.is_empty() && req.provider != ApiProvider::Custom {
        return Err(format!("Add your {} key in Settings > Accounts.", req.provider.label()));
    }

    match req.provider {
        ApiProvider::Anthropic => {
            let url = if base.ends_with("/v1/messages") {
                base.to_owned()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            };
            let messages: Vec<Value> = req
                .messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.text }))
                .collect();
            let body = json!({
                "model": model,
                "max_tokens": 8192,
                "stream": true,
                "messages": messages,
            })
            .to_string();
            Ok(BuiltHttp {
                url,
                headers: vec![
                    ("x-api-key".into(), key.to_owned()),
                    ("anthropic-version".into(), "2023-06-01".into()),
                ],
                body,
            })
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            let url = if base.ends_with("/chat/completions") {
                base.to_owned()
            } else {
                format!("{base}/chat/completions")
            };
            let messages: Vec<Value> = req
                .messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.text }))
                .collect();
            let mut payload = json!({
                "model": model,
                "stream": true,
                "messages": messages,
            });
            if req.provider == ApiProvider::OpenAi {
                payload["stream_options"] = json!({ "include_usage": true });
            }
            let mut headers = Vec::new();
            if !key.is_empty() {
                headers.push(("Authorization".into(), format!("Bearer {key}")));
            }
            Ok(BuiltHttp { url, headers, body: payload.to_string() })
        }
        ApiProvider::Gemini => {
            let url = format!(
                "{base}/v1beta/models/{model}:streamGenerateContent?alt=sse"
            );
            let contents: Vec<Value> = req
                .messages
                .iter()
                .map(|m| {
                    let role = if m.role == "assistant" { "model" } else { "user" };
                    json!({ "role": role, "parts": [{ "text": m.text }] })
                })
                .collect();
            let body = json!({ "contents": contents }).to_string();
            Ok(BuiltHttp {
                url,
                headers: vec![("x-goog-api-key".into(), key.to_owned())],
                body,
            })
        }
    }
}

// Bound each operation independently so active long-running turns can finish.
async fn provider_io<T, E: std::fmt::Display>(
    operation: impl Future<Output = Result<T, E>>,
) -> Result<T, String> {
    tokio::time::timeout(std::time::Duration::from_secs(120), operation).await
        .map_err(|_| "Provider stream timed out".to_string())?
        .map_err(|e| e.to_string())
}

/// Streams one reply, handing each piece to `emit`. Returns the token counts.
pub async fn stream_chat(req: &ApiRequest, emit: &mut (dyn FnMut(ApiEvent) + Send)) -> Result<Usage, String> {
    let run = async {
        clean(&req.api_key)?;
        clean(&req.model)?;
        clean(&req.base_url)?;
        let built = build_http_request(req)?;
        let parsed = parse_url(&built.url)?;
        match provider_io(connect(&parsed)).await? {
            Conn::Tls(stream) => execute_http(stream, &parsed, &built, req.provider, emit).await,
            Conn::Plain(stream) => execute_http(stream, &parsed, &built, req.provider, emit).await,
        }
    };
    run.await.map_err(|e| scrub(e, &req.api_key))
}

async fn execute_http<S>(
    mut stream: S,
    parsed: &ParsedUrl,
    built: &BuiltHttp,
    provider: ApiProvider,
    emit: &mut (dyn FnMut(ApiEvent) + Send),
) -> Result<Usage, String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let host_header = parsed.host_header();
    let mut head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        parsed.path_and_query,
        host_header,
        built.body.len(),
    );
    for (k, v) in &built.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");

    provider_io(stream.write_all(head.as_bytes())).await
        .map_err(|e| format!("Failed sending request headers: {e}"))?;
    provider_io(stream.write_all(built.body.as_bytes())).await
        .map_err(|e| format!("Failed sending request body: {e}"))?;
    provider_io(stream.flush()).await
        .map_err(|e| format!("Failed flushing request: {e}"))?;

    let mut reader = BufReader::new(stream);
    let status_line = http_line(&mut reader).await?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Malformed HTTP status: {}", status_line.trim()))?;

    let mut chunked = false;
    let mut length = None;
    for line in headers(&mut reader).await? {
        let (name, value) = line.split_once(':').ok_or("Malformed HTTP header")?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            if !value.trim().eq_ignore_ascii_case("chunked") || chunked {
                return Err("Unsupported transfer encoding".into());
            }
            chunked = true;
        } else if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() { return Err("Duplicate Content-Length".into()); }
            length = Some(value.trim().parse::<usize>().map_err(|_| "Invalid Content-Length")?);
        }
    }
    if chunked && length.is_some() { return Err("Ambiguous response length".into()); }

    if !(200..300).contains(&status_code) {
        let body = tokio::time::timeout(
            std::time::Duration::from_secs(15), read_error_body(&mut reader, chunked, length),
        ).await.unwrap_or_default();
        return Err(extract_api_error(status_code, &body));
    }

    let mut usage = Usage::default();
    let mut sse_buf = Vec::new();
    let mut finished = false;
    if chunked {
        loop {
            let size_line = http_line(&mut reader).await?;
            let hex = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16)
                .map_err(|_| format!("Malformed chunk size: {hex}"))?;
            if size == 0 {
                headers(&mut reader).await?;
                break;
            }
            if size > MAX_CHUNK {
                return Err("The provider sent an oversized chunk.".into());
            }
            let mut chunk = vec![0u8; size];
            provider_io(reader.read_exact(&mut chunk)).await
                .map_err(|e| format!("Stream chunk read error: {e}"))?;
            let mut crlf = [0u8; 2];
            provider_io(reader.read_exact(&mut crlf)).await.map_err(|e| format!("Missing chunk terminator: {e}"))?;
            if crlf != *b"\r\n" { return Err("Malformed chunk terminator".into()); }
            sse_buf.extend_from_slice(&chunk);
            drain_sse_lines(provider, &mut sse_buf, &mut usage, &mut finished, emit)?;
        }
    } else {
        let mut buf = [0u8; 4096];
        let mut remaining = length.unwrap_or(usize::MAX);
        while remaining != 0 {
            let limit = remaining.min(buf.len());
            let n = provider_io(reader.read(&mut buf[..limit])).await?;
            if n == 0 {
                if length.is_some() { return Err("Truncated HTTP response".into()); }
                break;
            }
            remaining -= n;
            sse_buf.extend_from_slice(&buf[..n]);
            drain_sse_lines(provider, &mut sse_buf, &mut usage, &mut finished, emit)?;
        }
    }
    if !sse_buf.is_empty() {
        sse_buf.push(b'\n');
        drain_sse_lines(provider, &mut sse_buf, &mut usage, &mut finished, emit)?;
    }

    if !finished { return Err("Provider stream ended before completion".into()); }
    Ok(usage)
}

async fn http_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Result<String, String> {
    let mut line = String::new();
    provider_io(reader.take(8192).read_line(&mut line)).await?;
    if !line.ends_with("\r\n") { return Err("Incomplete or oversized HTTP line".into()); }
    line.truncate(line.len() - 2);
    Ok(line)
}

async fn headers<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    loop {
        let line = http_line(reader).await?;
        if line.is_empty() { return Ok(lines); }
        if !line.contains(':') || lines.len() >= 128 { return Err("Invalid HTTP headers".into()); }
        lines.push(line);
    }
}

async fn read_error_body<R: AsyncRead + Unpin>(reader: &mut BufReader<R>, chunked: bool, length: Option<usize>) -> String {
    let mut out = Vec::new();
    if chunked {
        while out.len() < 16_384 {
            let Ok(size_line) = http_line(reader).await else { break };
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let Ok(size) = usize::from_str_radix(hex, 16) else { break };
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size.min(16_384 - out.len())];
            if reader.read_exact(&mut chunk).await.is_err() {
                break;
            }
            out.extend_from_slice(&chunk);
            if out.len() == 16_384 { break; }
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
        }
    } else {
        let limit = length.unwrap_or(16_384).min(16_384);
        let _ = reader.take(limit as u64).read_to_end(&mut out).await;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_api_error(status: u16, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        let msg = v
            .get("error")
            .and_then(|e| e.get("message").and_then(Value::as_str).or_else(|| e.as_str()))
            .or_else(|| v.get("message").and_then(Value::as_str));
        if let Some(m) = msg.filter(|s| !s.trim().is_empty()) {
            return format!("API error ({status}): {}", m.trim());
        }
    }
    let snippet = body.trim();
    if snippet.is_empty() {
        format!("API returned HTTP {status}")
    } else {
        let short: String = snippet.chars().take(240).collect();
        format!("API error ({status}): {short}")
    }
}

fn drain_sse_lines(
    provider: ApiProvider,
    buf: &mut Vec<u8>,
    usage: &mut Usage,
    finished: &mut bool,
    emit: &mut (dyn FnMut(ApiEvent) + Send),
) -> Result<(), String> {
    let mut consumed = 0;
    for line in buf.split_inclusive(|&byte| byte == b'\n') {
        if line.len() > MAX_CHUNK { return Err("Oversized provider event".into()); }
        if !line.ends_with(b"\n") { break; }
        consumed += line.len();
        let line = std::str::from_utf8(line).map_err(|_| "Invalid provider event encoding")?;
        let Some(data) = line.trim_end().strip_prefix("data:") else { continue };
        let data = data.trim();
        if data.is_empty() { continue; }
        if data == "[DONE]" && matches!(provider, ApiProvider::OpenAi | ApiProvider::Custom | ApiProvider::Kimi) {
            *finished = true;
            continue;
        }
        let v = serde_json::from_str::<Value>(data).map_err(|_| "Malformed provider event")?;
        *finished |= match provider {
            ApiProvider::Anthropic => v["type"] == "message_stop",
            ApiProvider::Gemini => v["candidates"][0]["finishReason"].is_string(),
            _ => v["choices"][0]["finish_reason"].is_string(),
        };
        for ev in parse_sse_json(provider, &v, usage)? {
            emit(ev);
        }
    }
    buf.drain(..consumed);
    Ok(())
}

fn parse_sse_json(
    provider: ApiProvider,
    v: &Value,
    usage: &mut Usage,
) -> Result<Vec<ApiEvent>, String> {
    let mut out = Vec::new();
    match provider {
        ApiProvider::Anthropic => {
            match v.get("type").and_then(Value::as_str).unwrap_or("") {
                "content_block_delta" => {
                    if let Some(delta) = v.get("delta") {
                        match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text_delta" => {
                                if let Some(t) = delta.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                                    out.push(ApiEvent::AgentChunk(t.to_owned()));
                                }
                            }
                            "thinking_delta" => {
                                if let Some(t) = delta.get("thinking").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                                    out.push(ApiEvent::ThoughtChunk(t.to_owned()));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "message_start" => {
                    if let Some(u) = v.get("message").and_then(|m| m.get("usage")) {
                        if let Some(i) = u.get("input_tokens").and_then(Value::as_u64) {
                            usage.input_tokens = i;
                        }
                        if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
                            usage.output_tokens = o;
                        }
                    }
                }
                "message_delta" => {
                    if let Some(o) = v.get("usage").and_then(|u| u.get("output_tokens")).and_then(Value::as_u64) {
                        usage.output_tokens = o;
                    }
                }
                "error" => {
                    let msg = v
                        .get("error")
                        .and_then(|e| e.get("message").and_then(Value::as_str))
                        .unwrap_or("Anthropic stream error");
                    return Err(msg.to_owned());
                }
                _ => {}
            }
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("API stream error");
                return Err(msg.to_owned());
            }
            if let Some(delta) = v
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(|c| c.get("delta"))
            {
                if let Some(r) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.push(ApiEvent::ThoughtChunk(r.to_owned()));
                }
                if let Some(t) = delta.get("content").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    out.push(ApiEvent::AgentChunk(t.to_owned()));
                }
            }
            if let Some(u) = v.get("usage") {
                if let Some(i) = u.get("prompt_tokens").and_then(Value::as_u64) {
                    usage.input_tokens = i;
                }
                if let Some(o) = u.get("completion_tokens").and_then(Value::as_u64) {
                    usage.output_tokens = o;
                }
            }
        }
        ApiProvider::Gemini => {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Gemini stream error");
                return Err(msg.to_owned());
            }
            if let Some(parts) = v
                .get("candidates")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_array)
            {
                for part in parts {
                    let Some(text) = part.get("text").and_then(Value::as_str) else {
                        continue;
                    };
                    if text.is_empty() {
                        continue;
                    }
                    if part.get("thought").and_then(Value::as_bool) == Some(true) {
                        out.push(ApiEvent::ThoughtChunk(text.to_owned()));
                    } else {
                        out.push(ApiEvent::AgentChunk(text.to_owned()));
                    }
                }
            }
            if let Some(u) = v.get("usageMetadata") {
                if let Some(i) = u.get("promptTokenCount").and_then(Value::as_u64) {
                    usage.input_tokens = i;
                }
                if let Some(o) = u.get("candidatesTokenCount").and_then(Value::as_u64) {
                    // Thinking is counted apart but billed as output.
                    usage.output_tokens = o + u.get("thoughtsTokenCount").and_then(Value::as_u64).unwrap_or(0);
                }
            }
        }
    }
    Ok(out)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn kimi_request() -> ApiRequest {
        ApiRequest {
            provider: ApiProvider::Kimi,
            api_key: "user-key".to_owned(),
            base_url: String::new(),
            model: String::new(),
            messages: vec![ApiMessage { role: "user".to_owned(), text: "Hello".to_owned() }],
        }
    }

    #[tokio::test]
    async fn error_message_does_not_wait_for_socket_close() {
        let (client, mut server) = tokio::io::duplex(128);
        server.write_all(b"deniednext").await.unwrap();
        let mut reader = BufReader::new(client);
        let body = tokio::time::timeout(
            std::time::Duration::from_secs(2), read_error_body(&mut reader, false, Some(6)),
        ).await.unwrap();
        assert_eq!(body, "denied");
        assert_eq!(reader.read_u8().await.unwrap(), b'n');
    }

    #[tokio::test]
    async fn chunk_framing_and_completion_are_both_required() {
        async fn check(data: &str, suffix: &str) -> bool {
            let (client, mut server) = tokio::io::duplex(8192);
            let http = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{data}{suffix}", data.len());
            server.write_all(http.as_bytes()).await.unwrap();
            server.shutdown().await.unwrap();
            let built = build_http_request(&kimi_request()).unwrap();
            let url = parse_url(&built.url).unwrap();
            execute_http(client, &url, &built, ApiProvider::Kimi, &mut |_| {}).await.is_ok()
        }
        let done = "data: [DONE]\n\n";
        let end = "\r\n0\r\n\r\n";
        assert!(check(done, end).await);
        assert!(!check(done, "\r\n").await);
        assert!(!check(done, "xx0\r\n\r\n").await);
        assert!(!check(done, "\r\n0\r\n").await);
        assert!(!check("data: {}\n\n", end).await);
        assert!(!check("data: oops\n\ndata: [DONE]\n\n", end).await);
    }

    #[test]
    fn kimi_uses_the_official_openai_compatible_api() {
        let req = kimi_request();
        let built = build_http_request(&req).unwrap();
        assert_eq!(built.url, "https://api.moonshot.ai/v1/chat/completions");
        assert_eq!(built.headers, [("Authorization".to_owned(), "Bearer user-key".to_owned())]);
        let body: Value = serde_json::from_str(&built.body).unwrap();
        assert_eq!(body["model"], "kimi-k3.1-pro");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["content"], "Hello");

        let (url, headers) = build_models_url_and_headers(ApiProvider::Kimi, "user-key", "").unwrap();
        assert_eq!(url, "https://api.moonshot.ai/v1/models");
        assert_eq!(headers[0].0, "Authorization");
        let models = parse_models_json(ApiProvider::Kimi, r#"{"data":[{"id":"kimi-k3.1-pro"}]}"#).unwrap();
        assert_eq!(models, [("kimi-k3.1-pro".to_owned(), "kimi-k3.1-pro".to_owned())]);
    }

    #[test]
    fn kimi_streams_reasoning_text_and_usage() {
        let mut usage = Usage::default();
        let events = parse_sse_json(ApiProvider::Kimi, &json!({
            "choices": [{"delta": {"reasoning_content": "Thinking", "content": "Answer"}}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 4}
        }), &mut usage).unwrap();
        assert_eq!(events, [ApiEvent::ThoughtChunk("Thinking".to_owned()), ApiEvent::AgentChunk("Answer".to_owned())]);
        assert_eq!(usage, Usage { input_tokens: 12, output_tokens: 4 });
    }

    #[test]
    fn backend_names_accept_kimi_and_moonshot() {
        assert_eq!(crate::orbit::backend::BackendKind::parse("kimi"), Some(crate::orbit::backend::BackendKind::Kimi));
        assert_eq!(crate::orbit::backend::BackendKind::parse("Moonshot"), Some(crate::orbit::backend::BackendKind::Kimi));
    }
}
