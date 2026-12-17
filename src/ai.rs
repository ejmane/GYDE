//! Thin client over the chat APIs we support.

use anyhow::{bail, Context, Result};
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::config::AiConfig;
use crate::util::{estimate_tokens, format_elapsed, truncate_chars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
    OpenRouter,
    Groq,
    Deepseek,
    Together,
    Mistral,
    Xai,
    LmStudio,
    Vllm,
}

impl Provider {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "openai" | "openai-compatible" | "oai" => Ok(Provider::OpenAi),
            "anthropic" | "claude" => Ok(Provider::Anthropic),
            "gemini" | "google" => Ok(Provider::Gemini),
            "ollama" | "local" => Ok(Provider::Ollama),
            "openrouter" | "or" => Ok(Provider::OpenRouter),
            "groq" => Ok(Provider::Groq),
            "deepseek" => Ok(Provider::Deepseek),
            "together" => Ok(Provider::Together),
            "mistral" => Ok(Provider::Mistral),
            "xai" | "grok" => Ok(Provider::Xai),
            "lmstudio" | "lm-studio" => Ok(Provider::LmStudio),
            "vllm" => Ok(Provider::Vllm),
            other => bail!(
                "unknown AI provider `{other}` (expected openai, anthropic, gemini, ollama, \
                 openrouter, groq, deepseek, together, mistral, xai, lmstudio or vllm)"
            ),
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Provider::OpenAi => "https://api.openai.com/v1",
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Provider::Ollama => "http://localhost:11434/v1",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Groq => "https://api.groq.com/openai/v1",
            Provider::Deepseek => "https://api.deepseek.com/v1",
            Provider::Together => "https://api.together.xyz/v1",
            Provider::Mistral => "https://api.mistral.ai/v1",
            Provider::Xai => "https://api.x.ai/v1",
            Provider::LmStudio => "http://localhost:1234/v1",
            Provider::Vllm => "http://localhost:8000/v1",
        }
    }

    fn key_envs(self) -> &'static [&'static str] {
        match self {
            Provider::OpenAi => &["OPENAI_API_KEY"],
            Provider::Anthropic => &["ANTHROPIC_API_KEY"],
            Provider::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            Provider::Ollama | Provider::LmStudio | Provider::Vllm => &[],
            Provider::OpenRouter => &["OPENROUTER_API_KEY"],
            Provider::Groq => &["GROQ_API_KEY"],
            Provider::Deepseek => &["DEEPSEEK_API_KEY"],
            Provider::Together => &["TOGETHER_API_KEY"],
            Provider::Mistral => &["MISTRAL_API_KEY"],
            Provider::Xai => &["XAI_API_KEY"],
        }
    }

    /// Local servers run without an API key and cost nothing.
    pub fn is_local(self) -> bool {
        matches!(self, Provider::Ollama | Provider::LmStudio | Provider::Vllm)
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::OpenAi => "openai-compatible",
            Provider::Anthropic => "anthropic",
            Provider::Gemini => "gemini",
            Provider::Ollama => "ollama",
            Provider::OpenRouter => "openrouter",
            Provider::Groq => "groq",
            Provider::Deepseek => "deepseek",
            Provider::Together => "together",
            Provider::Mistral => "mistral",
            Provider::Xai => "xai",
            Provider::LmStudio => "lmstudio",
            Provider::Vllm => "vllm",
        }
    }
}

pub struct AiClient {
    provider: Provider,
    base_url: String,
    model: String,
    api_key: String,
    temperature: f32,
    reasoning_effort: Option<String>,
    stream: bool,
    max_tokens: u32,
    retries: u32,
    http: Client,
    input_tokens: AtomicU64,
    output_tokens: AtomicU64,
}

impl AiClient {
    pub fn from_config(cfg: &AiConfig) -> Result<Self> {
        let provider = Provider::parse(&cfg.provider)?;
        let base_url = cfg
            .base_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| provider.default_base_url().to_string())
            .trim_end_matches('/')
            .to_string();
        let api_key = resolve_api_key(cfg, provider)?;
        // Total request timeout: streaming keeps the connection alive, so a
        // long generation is bounded by this value rather than a server cut.
        let http = Client::builder()
            .timeout(Duration::from_secs(cfg.request_timeout_secs.max(5)))
            .build()
            .context("building HTTP client")?;
        Ok(Self {
            provider,
            base_url,
            model: cfg.model.clone(),
            api_key,
            temperature: cfg.temperature,
            reasoning_effort: cfg
                .reasoning_effort
                .clone()
                .filter(|s| !s.trim().is_empty()),
            stream: cfg.stream,
            max_tokens: cfg.max_output_tokens,
            retries: cfg.retries,
            http,
            input_tokens: AtomicU64::new(0),
            output_tokens: AtomicU64::new(0),
        })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn provider_name(&self) -> &'static str {
        self.provider.label()
    }

    /// Input and output tokens reported by the API during this run.
    pub fn usage(&self) -> (u64, u64) {
        (
            self.input_tokens.load(Ordering::Relaxed),
            self.output_tokens.load(Ordering::Relaxed),
        )
    }

    fn record_usage(&self, body: &str) {
        let Ok(value) = serde_json::from_str::<Value>(body) else {
            return;
        };
        let usage = &value["usage"];
        let (input, output) = match self.provider {
            Provider::Anthropic => (
                usage["input_tokens"].as_u64().unwrap_or(0)
                    + usage["cache_read_input_tokens"].as_u64().unwrap_or(0),
                usage["output_tokens"].as_u64().unwrap_or(0),
            ),
            _ => (
                usage["prompt_tokens"].as_u64().unwrap_or(0),
                usage["completion_tokens"].as_u64().unwrap_or(0),
            ),
        };
        self.input_tokens.fetch_add(input, Ordering::Relaxed);
        self.output_tokens.fetch_add(output, Ordering::Relaxed);
    }

    pub fn describe(&self) -> String {
        format!(
            "{} · {} · {}",
            self.provider_name(),
            self.model,
            self.base_url
        )
    }

    pub fn complete(&self, system: &str, user: &str) -> Result<String> {
        let (url, request) = match self.provider {
            Provider::Anthropic => {
                let body = json!({
                    "model": self.model,
                    "max_tokens": self.max_tokens,
                    "temperature": self.temperature,
                    "system": system,
                    "messages": [{ "role": "user", "content": user }],
                });
                let url = format!("{}/v1/messages", self.base_url);
                (
                    url.clone(),
                    self.http
                        .post(&url)
                        .header("x-api-key", &self.api_key)
                        .header("anthropic-version", "2023-06-01")
                        .json(&body),
                )
            }
            _ => {
                let mut body = json!({
                    "model": self.model,
                    "temperature": self.temperature,
                    "max_tokens": self.max_tokens,
                    "messages": [
                        { "role": "system", "content": system },
                        { "role": "user", "content": user },
                    ],
                });
                if let Some(effort) = &self.reasoning_effort {
                    body["reasoning_effort"] = json!(effort);
                }
                if self.stream {
                    body["stream"] = json!(true);
                }
                let url = format!("{}/chat/completions", self.base_url);
                let mut req = self.http.post(&url).json(&body);
                if !self.api_key.is_empty() {
                    req = req.bearer_auth(&self.api_key);
                }
                (url, req)
            }
        };

        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let started = Instant::now();
            let response = match request.try_clone() {
                Some(req) => send_with_heartbeat(req),
                None => {
                    // Request bodies are small; cloning is supported, but fall
                    // back to rebuilding on the rare error.
                    bail!("internal error: could not retry request to {url}");
                }
            };
            let elapsed = started.elapsed();

            let response = match response {
                Ok(r) => r,
                Err(err) => {
                    if attempt <= self.retries {
                        let wait = backoff(attempt);
                        eprintln!(
                            "  ! network error after {} ({err}); retrying {}/{} in {}",
                            format_elapsed(elapsed),
                            attempt,
                            self.retries,
                            format_elapsed(wait)
                        );
                        std::thread::sleep(wait);
                        continue;
                    }
                    return Err(err).with_context(|| {
                        format!(
                            "request to {url} failed after {}",
                            format_elapsed(elapsed)
                        )
                    });
                }
            };

            let status = response.status();
            let request_id = response
                .headers()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);

            if status.is_success() {
                if self.stream && self.provider != Provider::Anthropic {
                    match parse_openai_stream(BufReader::new(response)) {
                        Ok(text) => {
                            // Streaming chunks carry no usage, so estimate.
                            self.input_tokens.fetch_add(
                                (estimate_tokens(system) + estimate_tokens(user)) as u64,
                                Ordering::Relaxed,
                            );
                            self.output_tokens
                                .fetch_add(estimate_tokens(&text) as u64, Ordering::Relaxed);
                            return Ok(text);
                        }
                        Err(StreamError::Retryable(err)) if attempt <= self.retries => {
                            let wait = backoff(attempt);
                            eprintln!(
                                "  ! AI stream failed after {} ({err}); retrying {}/{} in {}",
                                format_elapsed(started.elapsed()),
                                attempt,
                                self.retries,
                                format_elapsed(wait)
                            );
                            std::thread::sleep(wait);
                            continue;
                        }
                        Err(StreamError::Retryable(err) | StreamError::Fatal(err)) => {
                            return Err(err);
                        }
                    }
                }
                let body = response.text().unwrap_or_default();
                let text = match self.provider {
                    Provider::Anthropic => parse_anthropic(&body),
                    _ => parse_openai(&body),
                }?;
                self.record_usage(&body);
                return Ok(text);
            }

            let body = response.text().unwrap_or_default();
            let retryable = status.as_u16() == 429 || status.is_server_error();
            if retryable && attempt <= self.retries {
                let wait = backoff(attempt);
                eprintln!(
                    "  ! AI request failed with {status} after {}{}; retrying {}/{} in {}",
                    format_elapsed(elapsed),
                    request_id
                        .as_deref()
                        .map(|id| format!(" [request id: {id}]"))
                        .unwrap_or_default(),
                    attempt,
                    self.retries,
                    format_elapsed(wait)
                );
                std::thread::sleep(wait);
                continue;
            }

            let hint = if status.as_u16() == 401 || status.as_u16() == 403 {
                "\nCheck your API key in config.toml (ai.api_key or ai.api_key_env)."
            } else {
                ""
            };
            let request_note = request_id
                .map(|id| format!("\nRequest id: {id}"))
                .unwrap_or_default();
            bail!(
                "AI request failed with {status}: {}{request_note}{hint}",
                truncate_chars(body.trim(), 500)
            );
        }
    }
}

/// Exponential backoff with jitter for retries: 5s, 10s, 20s, 40s, capped at
/// 60s, plus up to 20% random-ish jitter so parallel clients don't sync up.
fn backoff(attempt: u32) -> Duration {
    let base = 5u64
        .saturating_mul(1 << attempt.saturating_sub(1).min(4))
        .min(60);
    let jitter_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::from(d.subsec_nanos()) % (base * 200).max(1))
        .unwrap_or(0);
    Duration::from_secs(base) + Duration::from_millis(jitter_ms)
}

fn resolve_api_key(cfg: &AiConfig, provider: Provider) -> Result<String> {
    if let Some(key) = cfg.api_key.as_ref().filter(|k| !k.trim().is_empty()) {
        return Ok(key.trim().to_string());
    }
    if let Some(name) = cfg.api_key_env.as_ref().filter(|n| !n.trim().is_empty()) {
        if let Ok(value) = std::env::var(name) {
            if !value.trim().is_empty() {
                return Ok(value.trim().to_string());
            }
        }
    }
    let candidates = provider.key_envs();
    for name in candidates {
        if let Ok(value) = std::env::var(name) {
            if !value.trim().is_empty() {
                return Ok(value.trim().to_string());
            }
        }
    }
    if provider.is_local() {
        return Ok(String::new());
    }
    bail!(
        "no API key found: set `ai.api_key` or `ai.api_key_env` in config.toml, \
         or export {}",
        candidates.first().copied().unwrap_or("API_KEY")
    )
}

/// Send the request while showing a heartbeat on stderr, so a long reasoning
/// call never looks like a hang. Only draws when stderr is a terminal.
fn send_with_heartbeat(request: RequestBuilder) -> reqwest::Result<Response> {
    if !std::io::stderr().is_terminal() {
        return request.send();
    }
    let (tx, rx) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            let mut secs = 0u64;
            loop {
                match rx.recv_timeout(Duration::from_secs(5)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        secs += 5;
                        eprint!("\r  … waiting for the AI ({secs}s)");
                        let _ = std::io::stderr().flush();
                    }
                    _ => break,
                }
            }
        });
        let response = request.send();
        let _ = tx.send(());
        // Clear the heartbeat line.
        eprint!("\r{}\r", " ".repeat(48));
        let _ = std::io::stderr().flush();
        response
    })
}

enum StreamError {
    /// Connection dropped or the stream ended early: retrying may help.
    Retryable(anyhow::Error),
    /// The model finished (or hit the cap); retrying would change nothing.
    Fatal(anyhow::Error),
}

/// Assemble an OpenAI-compatible SSE stream into the final answer text.
fn parse_openai_stream<R: BufRead>(reader: R) -> std::result::Result<String, StreamError> {
    let show_progress = std::io::stderr().is_terminal();
    let mut answer = String::new();
    let mut reasoning_chars = 0usize;
    let mut finish_reason = String::new();
    let mut done = false;
    let mut last_update = Instant::now();

    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(err) => {
                return Err(StreamError::Retryable(
                    anyhow::Error::new(err).context("reading the AI stream"),
                ))
            }
        };
        let Some(data) = line.trim_end().strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() {
            continue;
        }
        if data == "[DONE]" {
            done = true;
            break;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(error) = value.get("error").filter(|e| !e.is_null()) {
            return Err(StreamError::Retryable(anyhow::anyhow!(
                "the AI stream returned an error: {}",
                truncate_chars(&error.to_string(), 400)
            )));
        }
        let choice = &value["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            finish_reason = reason.to_string();
        }
        let delta = &choice["delta"];
        match &delta["content"] {
            Value::String(text) => answer.push_str(text),
            Value::Array(items) => {
                for item in items {
                    if let Some(text) = item["text"].as_str() {
                        answer.push_str(text);
                    }
                }
            }
            _ => {}
        }
        if let Some(reasoning) = delta["reasoning"].as_str() {
            reasoning_chars += reasoning.chars().count();
        }
        if show_progress && last_update.elapsed() >= Duration::from_secs(5) {
            eprint!(
                "\r  … receiving: {} answer chars · {} reasoning chars",
                compact_chars(answer.chars().count()),
                compact_chars(reasoning_chars)
            );
            let _ = std::io::stderr().flush();
            last_update = Instant::now();
        }
    }

    if show_progress {
        eprint!("\r{}\r", " ".repeat(64));
        let _ = std::io::stderr().flush();
    }
    if finish_reason == "length" {
        return Err(StreamError::Fatal(anyhow::anyhow!(
            "the model hit the output limit before answering: reasoning and answer share \
             `ai.max_output_tokens`. Raise it in config.toml (or lower ai.reasoning_effort \
             if your model supports it)."
        )));
    }
    if !done {
        return Err(StreamError::Retryable(anyhow::anyhow!(
            "the AI stream ended before [DONE] ({} answer chars received)",
            answer.chars().count()
        )));
    }
    if answer.trim().is_empty() {
        return Err(StreamError::Fatal(anyhow::anyhow!(
            "the AI stream returned no answer text (finish reason: {finish_reason})"
        )));
    }
    Ok(answer)
}

fn compact_chars(n: usize) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{:.1}k", n as f64 / 1000.0)
    }
}

fn parse_openai(body: &str) -> Result<String> {
    let value: Value = serde_json::from_str(body).context("AI returned invalid JSON")?;
    let choice = &value["choices"][0];
    let content = &choice["message"]["content"];
    if let Some(s) = content.as_str() {
        return Ok(s.to_string());
    }
    if let Some(items) = content.as_array() {
        let mut out = String::new();
        for item in items {
            if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                out.push_str(text);
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    if choice["finish_reason"].as_str() == Some("length") {
        bail!(
            "the model hit the output limit before answering: reasoning and answer share \
             `ai.max_output_tokens`. Raise it in config.toml (or lower ai.reasoning_effort \
             if your model supports it)."
        );
    }
    bail!(
        "unexpected AI response: {}",
        truncate_chars(&value.to_string(), 400)
    )
}

fn parse_anthropic(body: &str) -> Result<String> {
    let value: Value = serde_json::from_str(body).context("AI returned invalid JSON")?;
    if let Some(items) = value["content"].as_array() {
        let mut out = String::new();
        for item in items {
            if item["type"] == "text" {
                if let Some(text) = item["text"].as_str() {
                    out.push_str(text);
                }
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    bail!(
        "unexpected AI response: {}",
        truncate_chars(&value.to_string(), 400)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers() {
        assert_eq!(Provider::parse("openai").unwrap(), Provider::OpenAi);
        assert_eq!(Provider::parse("Claude").unwrap(), Provider::Anthropic);
        assert!(Provider::parse("nope").is_err());
    }

    #[test]
    fn provider_presets() {
        assert_eq!(Provider::parse("openrouter").unwrap(), Provider::OpenRouter);
        assert_eq!(Provider::parse("Groq").unwrap(), Provider::Groq);
        assert_eq!(Provider::parse("lm-studio").unwrap(), Provider::LmStudio);
        assert!(Provider::parse("lmstudio").unwrap().is_local());
        assert_eq!(
            Provider::parse("vllm").unwrap().default_base_url(),
            "http://localhost:8000/v1"
        );
        assert!(!Provider::parse("deepseek").unwrap().is_local());
    }

    #[test]
    fn parses_openai_response() {
        let body = r#"{"choices":[{"message":{"content":"hello"}}]}"#;
        assert_eq!(parse_openai(body).unwrap(), "hello");
    }

    #[test]
    fn truncated_response_is_explained() {
        let body = r#"{"choices":[{"finish_reason":"length","message":{"content":null,"reasoning":"..."}}]}"#;
        let err = parse_openai(body).unwrap_err().to_string();
        assert!(err.contains("output limit"), "{err}");
    }

    #[test]
    fn parses_anthropic_response() {
        let body = r#"{"content":[{"type":"text","text":"hi"}]}"#;
        assert_eq!(parse_anthropic(body).unwrap(), "hi");
    }

    #[test]
    fn assembles_openai_stream() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning\":\"thinking\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let text = parse_openai_stream(std::io::Cursor::new(sse)).ok().unwrap();
        assert_eq!(text, "hello");
    }

    #[test]
    fn truncated_stream_is_fatal() {
        let sse = "data: {\"choices\":[{\"finish_reason\":\"length\",\"delta\":{}}]}\n\n";
        match parse_openai_stream(std::io::Cursor::new(sse)) {
            Err(StreamError::Fatal(err)) => assert!(err.to_string().contains("output limit")),
            _ => panic!("expected a fatal stream error"),
        }
    }

    #[test]
    fn early_eof_stream_is_retryable() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n";
        match parse_openai_stream(std::io::Cursor::new(sse)) {
            Err(StreamError::Retryable(err)) => assert!(err.to_string().contains("[DONE]")),
            _ => panic!("expected a retryable stream error"),
        }
    }
}
