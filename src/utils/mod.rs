//! Shared helpers: env config, database pool, id generation, R2 storage,
//! embeddings, search query expansion, OCR, the background document-ingest
//! pipeline, per-user limits and usage counters, and response-surviving task
//! spawning for background jobs.
//!
//! App wiring (`app`, `state`, `auth`, `openapi`, `routes`, `entities`) lives
//! at the crate root; everything here is supporting infrastructure.

pub mod background;
pub mod clock;
pub mod config;
pub mod db;
pub mod download;
pub mod embeddings;
pub mod id;
pub mod ingest;
pub mod limits;
pub mod ocr;
pub mod pdf;
pub mod query_expansion;
pub mod rate_limit;
pub mod s3;
pub mod scope;
pub mod stt;
pub mod usage;
