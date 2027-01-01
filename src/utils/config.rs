//! Environment-driven configuration held in [`AppState`](crate::state::AppState).
//!
//! Only genuinely optional values get defaults (`AWS_REGION` → `"auto"`,
//! `MAX_UPLOAD_BYTES` → 50 MiB, `EMBEDDING_MODEL` → OpenAI default,
//! `CHAT_MODEL` → `gpt-6-luna`, `OCR_ENABLED` → on,
//! `OCR_MODEL` → `gpt-6-luna`, `OCR_CONCURRENCY` → 12,
//! `STT_MODEL` → `elevenlabs/scribe-v2`; `LIMIT_*` → see
//! [`Limits`](crate::utils::limits::Limits)).
//! Everything else (bucket, endpoint, credentials, auth server, database URL)
//! must be set — fail fast with a clear message instead of a half-working app.

/// Canonical embedding model (OpenAI): `text-embedding-3-large`.
/// Native size is 3072; we request **1536** via OpenAI's `dimensions`
/// parameter (Matryoshka truncation) because pgvector HNSW indexes allow at
/// most 2000 dimensions. Vectors written by an older model still need a
/// re-embed — same width, different space (`POST /api/files/:id/reindex`).
pub const DEFAULT_EMBEDDING_MODEL: &str = "text-embedding-3-large";

/// Default chat model (OpenAI id) for the RAG assistant, on OpenAI with
/// `OPENAI_API_KEY` so the hosted code interpreter runs natively. Ids with a
/// provider prefix (e.g. `anthropic/claude-haiku-5.5`) go to OpenRouter's
/// Responses API with `OPENROUTER_API_KEY`.
pub const DEFAULT_CHAT_MODEL: &str = "gpt-6-luna";

/// Model used for the web-search grounding call inside the `web_search`
/// tool. A small, well-established id keeps this cheap.
pub const DEFAULT_WEB_SEARCH_MODEL: &str = "gpt-6-luna";

/// Default OCR model (OpenAI id): cheap, vision-capable, run with reasoning
/// effort `none` so it only transcribes.
pub const DEFAULT_OCR_MODEL: &str = "gpt-6-luna";

/// Default max concurrent OCR page requests per file. Each page is one
/// I/O-bound request, so this bounds burst load on the OpenAI rate limit,
/// not CPU.
pub const DEFAULT_OCR_CONCURRENCY: usize = 12;

/// Default speech-to-text model (OpenRouter id) for chat voice input: accurate
/// on Hindi, English and Hindi-English mix (English words stay in Latin
/// script), ~2s per short clip. See [`crate::utils::stt`].
pub const DEFAULT_STT_MODEL: &str = "elevenlabs/scribe-v2";

/// Default model (OpenRouter id) that expands short search queries into
/// related keywords. Measured from India with `provider.sort = "latency"`:
/// ~1.0s median vs ~2.6s for `gpt-6-luna` on the same prompt.
pub const DEFAULT_QUERY_EXPANSION_MODEL: &str = "deepseek/deepseek-v4.1-flash";

/// Default max upload size: 50 MiB.
pub const DEFAULT_MAX_UPLOAD_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct EnvConfig {
  /// Origin of the self-hosted Better Auth server (`PUBLIC_BETTER_AUTH_URL`),
  /// without a trailing slash. The frontend reads the same variable.
  pub better_auth_url: String,
  /// R2 bucket name (`S3_BUCKET`).
  pub s3_bucket: String,
  /// R2 S3 API endpoint (`S3_ENDPOINT_URL`, e.g. `https://<account>.r2.cloudflarestorage.com`).
  pub s3_endpoint: String,
  /// AWS region — `"auto"` is correct for R2 (`AWS_REGION`, default `"auto"`).
  pub aws_region: String,
  /// Max single-file upload size in bytes (`MAX_UPLOAD_BYTES`, default 50 MiB).
  pub max_upload_bytes: u64,
  /// Sign the byte count into upload URLs (`SIGN_UPLOAD_SIZE`, default
  /// `false`), so storage refuses a body of any other size.
  pub sign_upload_size: bool,
  /// Embedding model id (`EMBEDDING_MODEL`, default [`DEFAULT_EMBEDDING_MODEL`]).
  pub embedding_model: String,
  /// Chat model id for the RAG assistant (`CHAT_MODEL`, default
  /// [`DEFAULT_CHAT_MODEL`]). Prefixed OpenRouter ids use
  /// `OPENROUTER_API_KEY`; unprefixed OpenAI ids use `OPENAI_API_KEY`.
  pub chat_model: String,
  /// Model id for the web-search grounding call (`WEB_SEARCH_MODEL`, default
  /// [`DEFAULT_WEB_SEARCH_MODEL`]).
  pub web_search_model: String,
  /// OpenAI key (`OPENAI_API_KEY`). Optional at boot so the API can
  /// serve files without AI configured; embedding/search errors clearly if unset.
  pub openai_api_key: Option<String>,
  /// OpenRouter key (`OPENROUTER_API_KEY`). Used by query expansion, voice
  /// input, and prefixed (OpenRouter) chat model ids; without it those
  /// features are unavailable.
  pub openrouter_api_key: Option<String>,
  /// Model that expands short search queries (`QUERY_EXPANSION_MODEL`,
  /// default [`DEFAULT_QUERY_EXPANSION_MODEL`]). Uses `OPENROUTER_API_KEY`.
  pub query_expansion_model: String,
  /// OCR for images and scanned PDF pages (`OCR_ENABLED`, default `true`;
  /// `false`/`0`/`off`/`no` disables). Effective only with `OPENAI_API_KEY`.
  pub ocr_enabled: bool,
  /// Vision model for OCR (`OCR_MODEL`, default [`DEFAULT_OCR_MODEL`]).
  pub ocr_model: String,
  /// Max concurrent OCR requests per file (`OCR_CONCURRENCY`, default
  /// [`DEFAULT_OCR_CONCURRENCY`]).
  pub ocr_concurrency: usize,
  /// Speech-to-text model for voice input (`STT_MODEL`, default
  /// [`DEFAULT_STT_MODEL`]). Uses `OPENROUTER_API_KEY`.
  pub stt_model: String,
  /// Per-user limits and the server-wide AI budget (`LIMIT_*`).
  pub limits: crate::utils::limits::Limits,
}

impl EnvConfig {
  /// OCR settings when OCR is enabled and a key is configured.
  pub fn ocr_settings(&self) -> Option<crate::utils::ocr::OcrSettings> {
    if !self.ocr_enabled {
      return None;
    }
    let api_key = self.openai_api_key.clone()?;
    Some(crate::utils::ocr::OcrSettings {
      api_key,
      model: self.ocr_model.clone(),
      concurrency: self.ocr_concurrency,
    })
  }

  /// Query-expansion settings when an OpenRouter key is configured.
  pub fn query_expansion_settings(
    &self,
  ) -> Option<crate::utils::query_expansion::ExpansionSettings> {
    Some(crate::utils::query_expansion::ExpansionSettings {
      api_key: self.openrouter_api_key.clone()?,
      model: self.query_expansion_model.clone(),
    })
  }

  /// Speech-to-text settings when an OpenRouter key is configured.
  pub fn stt_settings(&self) -> Option<crate::utils::stt::SttSettings> {
    Some(crate::utils::stt::SttSettings {
      api_key: self.openrouter_api_key.clone()?,
      model: self.stt_model.clone(),
    })
  }
}

fn required_var(name: &str) -> Result<String, String> {
  match std::env::var(name) {
    Ok(v) if !v.trim().is_empty() => Ok(v.trim().to_string()),
    _ => Err(format!("{name} must be set: missing environment variable")),
  }
}

fn optional_var(name: &str) -> Option<String> {
  std::env::var(name)
    .ok()
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
}

impl EnvConfig {
  pub fn from_env() -> Result<Self, String> {
    let better_auth_url = required_var("PUBLIC_BETTER_AUTH_URL")?
      .trim_end_matches('/')
      .to_string();
    if !better_auth_url.starts_with("http://") && !better_auth_url.starts_with("https://") {
      return Err("PUBLIC_BETTER_AUTH_URL must be set: expected an http(s) URL".to_string());
    }
    let s3_bucket = required_var("S3_BUCKET")?;
    let s3_endpoint = required_var("S3_ENDPOINT_URL")?;
    if !s3_endpoint.starts_with("http://") && !s3_endpoint.starts_with("https://") {
      return Err("S3_ENDPOINT_URL must be set: expected an http(s) URL".to_string());
    }
    let aws_region = optional_var("AWS_REGION")
      .or_else(|| optional_var("S3_REGION"))
      .unwrap_or_else(|| "auto".to_string());
    let max_upload_bytes = match optional_var("MAX_UPLOAD_BYTES") {
      Some(raw) => raw.parse::<u64>().map_err(|_| {
        "MAX_UPLOAD_BYTES must be set: expected a positive integer byte count".to_string()
      })?,
      None => DEFAULT_MAX_UPLOAD_BYTES,
    };
    if max_upload_bytes == 0 {
      return Err(
        "MAX_UPLOAD_BYTES must be set: expected a positive integer byte count".to_string(),
      );
    }
    let embedding_model =
      optional_var("EMBEDDING_MODEL").unwrap_or_else(|| DEFAULT_EMBEDDING_MODEL.to_string());
    let chat_model = optional_var("CHAT_MODEL").unwrap_or_else(|| DEFAULT_CHAT_MODEL.to_string());
    let web_search_model =
      optional_var("WEB_SEARCH_MODEL").unwrap_or_else(|| DEFAULT_WEB_SEARCH_MODEL.to_string());

    let ocr_enabled = match optional_var("OCR_ENABLED") {
      Some(raw) => !matches!(raw.to_lowercase().as_str(), "false" | "0" | "off" | "no"),
      None => true,
    };
    let ocr_model = optional_var("OCR_MODEL").unwrap_or_else(|| DEFAULT_OCR_MODEL.to_string());
    let ocr_concurrency = match optional_var("OCR_CONCURRENCY") {
      Some(raw) => match raw.parse::<usize>() {
        Ok(n) if n > 0 => n,
        _ => {
          return Err("OCR_CONCURRENCY must be set: expected a positive integer".to_string());
        }
      },
      None => DEFAULT_OCR_CONCURRENCY,
    };

    Ok(Self {
      better_auth_url,
      s3_bucket,
      s3_endpoint,
      aws_region,
      max_upload_bytes,
      sign_upload_size: optional_var("SIGN_UPLOAD_SIZE")
        .is_some_and(|v| matches!(v.to_lowercase().as_str(), "true" | "1" | "on" | "yes")),
      embedding_model,
      chat_model,
      web_search_model,
      openai_api_key: optional_var("OPENAI_API_KEY"),
      openrouter_api_key: optional_var("OPENROUTER_API_KEY"),
      query_expansion_model: optional_var("QUERY_EXPANSION_MODEL")
        .unwrap_or_else(|| DEFAULT_QUERY_EXPANSION_MODEL.to_string()),
      ocr_enabled,
      ocr_model,
      ocr_concurrency,
      stt_model: optional_var("STT_MODEL").unwrap_or_else(|| DEFAULT_STT_MODEL.to_string()),
      limits: crate::utils::limits::Limits::from_vars(optional_var)?,
    })
  }
}
