//! Thin client over the chat APIs we support.

use anyhow::{bail, Context, Result};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::time::Duration;

use crate::config::AiConfig;
use crate::util::truncate_chars;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
}

impl Provider {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "openai" | "openai-compatible" | "oai" => Ok(Provider::OpenAi),
            "anthropic" | "claude" => Ok(Provider::Anthropic),
            "gemini" | "google" => Ok(Provider::Gemini),
            "ollama" | "local" => Ok(Provider::Ollama),
            other => bail!(
                "unknown AI provider `{other}` (expected openai, anthropic, gemini or ollama)"
            ),
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Provider::OpenAi => "https://api.openai.com/v1",
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Provider::Ollama => "http://localhost:11434/v1",
        }
    }
}

pub struct AiClient {
    provider: Provider,
    base_url: String,
    model: String,
    api_key: String,
    temperature: f32,
    max_tokens: u32,
    retries: u32,
    http: Client,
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
            max_tokens: cfg.max_output_tokens,
            retries: cfg.retries,
            http,
        })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn provider_name(&self) -> &'static str {
        match self.provider {
            Provider::OpenAi => "openai-compatible",
            Provider::Anthropic => "anthropic",
            Provider::Gemini => "gemini",
            Provider::Ollama => "ollama",
        }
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
                let body = json!({
                    "model": self.model,
                    "temperature": self.temperature,
                    "max_tokens": self.max_tokens,
                    "messages": [
                        { "role": "system", "content": system },
                        { "role": "user", "content": user },
                    ],
                });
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
            let response = match request.try_clone() {
                Some(req) => req.send(),
                None => {
                    // Request bodies are small; cloning is supported, but fall
                    // back to rebuilding on the rare error.
                    bail!("internal error: could not retry request to {url}");
                }
            };

            let response = match response {
                Ok(r) => r,
                Err(err) => {
                    if attempt <= self.retries {
                        eprintln!(
                            "  ! network error ({err}); retrying {attempt}/{}",
                            self.retries
                        );
                        std::thread::sleep(Duration::from_secs(2 * attempt as u64));
                        continue;
                    }
                    return Err(err).with_context(|| format!("request to {url} failed"));
                }
            };

            let status = response.status();
            let body = response.text().unwrap_or_default();

            if status.is_success() {
                return match self.provider {
                    Provider::Anthropic => parse_anthropic(&body),
                    _ => parse_openai(&body),
                };
            }

            let retryable = status.as_u16() == 429 || status.is_server_error();
            if retryable && attempt <= self.retries {
                eprintln!(
                    "  ! AI request failed with {status}; retrying {attempt}/{}",
                    self.retries
                );
                std::thread::sleep(Duration::from_secs(2 * attempt as u64));
                continue;
            }

            let hint = if status.as_u16() == 401 || status.as_u16() == 403 {
                "\nCheck your API key in config.toml (ai.api_key or ai.api_key_env)."
            } else {
                ""
            };
            bail!(
                "AI request failed with {status}: {}{hint}",
                truncate_chars(body.trim(), 500)
            );
        }
    }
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
    let candidates: &[&str] = match provider {
        Provider::OpenAi => &["OPENAI_API_KEY"],
        Provider::Anthropic => &["ANTHROPIC_API_KEY"],
        Provider::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        Provider::Ollama => &[],
    };
    for name in candidates {
        if let Ok(value) = std::env::var(name) {
            if !value.trim().is_empty() {
                return Ok(value.trim().to_string());
            }
        }
    }
    if provider == Provider::Ollama {
        return Ok(String::new());
    }
    bail!(
        "no API key found: set `ai.api_key` or `ai.api_key_env` in config.toml, \
         or export {}",
        candidates.first().copied().unwrap_or("API_KEY")
    )
}

fn parse_openai(body: &str) -> Result<String> {
    let value: Value = serde_json::from_str(body).context("AI returned invalid JSON")?;
    let content = &value["choices"][0]["message"]["content"];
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
    fn parses_openai_response() {
        let body = r#"{"choices":[{"message":{"content":"hello"}}]}"#;
        assert_eq!(parse_openai(body).unwrap(), "hello");
    }

    #[test]
    fn parses_anthropic_response() {
        let body = r#"{"content":[{"type":"text","text":"hi"}]}"#;
        assert_eq!(parse_anthropic(body).unwrap(), "hi");
    }
}
