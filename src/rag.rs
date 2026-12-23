//! Hybrid dense vector + sparse BM25 local RAG engine using Reciprocal Rank Fusion (RRF).

use crate::ai_research::LegalResearchEngine;
use crate::shepard::GoodLawSignal;
use crate::statute_mapper::{canonical_statute_tokens, expand_search_query};
use crate::storage::StorageManager;
use anyhow::{bail, Result};
use rusqlite::{params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

pub const LOCAL_EMBED_DIM: usize = 384;

/// Trait implemented by deterministic local and HTTP-backed embedding providers.
pub trait EmbeddingProvider: Send + Sync {
    fn dim(&self) -> usize;
    fn embed(&self, text: &str) -> Result<Vec<f32>>;
}

/// Deterministic 384-d local legal embedder using word unigrams, word bigrams,
/// character 3/4-grams, and canonical IPC/BNS/CrPC/BNSS/IEA/BSA statute IDs,
/// signed-hashed via SHA-256 and L2-normalized.
#[derive(Debug, Clone, Default)]
pub struct LocalLegalEmbedder;

impl LocalLegalEmbedder {
    pub fn new() -> Self {
        Self
    }

    fn hash_feature(feature: &str, dim: usize) -> (usize, f32) {
        let mut hasher = Sha256::new();
        hasher.update(feature.as_bytes());
        let digest = hasher.finalize();
        let idx_bytes = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
        let bucket = (idx_bytes as usize) % dim;
        let sign = if digest[4] & 1 == 0 { 1.0 } else { -1.0 };
        (bucket, sign)
    }
}

impl EmbeddingProvider for LocalLegalEmbedder {
    fn dim(&self) -> usize {
        LOCAL_EMBED_DIM
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut counts: HashMap<String, f32> = HashMap::new();
        let engine = LegalResearchEngine::new();
        let tokens = engine.tokenize(text);

        for tok in &tokens {
            *counts.entry(format!("w:{}", tok)).or_insert(0.0) += 1.0;
            let chars: Vec<char> = tok.chars().collect();
            for n in [3usize, 4usize] {
                if chars.len() >= n {
                    for win in chars.windows(n) {
                        let gram: String = win.iter().collect();
                        *counts.entry(format!("g{}:{}", n, gram)).or_insert(0.0) += 0.35;
                    }
                }
            }
        }
        for pair in tokens.windows(2) {
            *counts
                .entry(format!("bg:{}_{}", pair[0], pair[1]))
                .or_insert(0.0) += 1.25;
        }
        // Canonical statute tokens get high weight so cross-era provisions align densely
        for canon in canonical_statute_tokens(text) {
            *counts.entry(canon).or_insert(0.0) += 4.0;
        }

        let mut vec = vec![0.0f32; LOCAL_EMBED_DIM];
        for (feat, tf) in counts {
            let weight = if tf > 0.0 { 1.0 + tf.ln() } else { 0.0 };
            let (bucket, sign) = Self::hash_feature(&feat, LOCAL_EMBED_DIM);
            vec[bucket] += sign * weight;
        }

        let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm > 0.0 {
            for v in &mut vec {
                *v /= norm;
            }
        }
        Ok(vec)
    }
}

/// Optional HTTP embedding client supporting OpenAI-compatible `/v1/embeddings`
/// and Ollama `/api/embeddings`.
pub struct HttpEmbedder {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    dim_hint: usize,
    client: reqwest::blocking::Client,
}

impl HttpEmbedder {
    pub fn new(base_url: String, model: String, api_key: Option<String>) -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            model,
            api_key,
            dim_hint: 0,
            client,
        })
    }
}

impl EmbeddingProvider for HttpEmbedder {
    fn dim(&self) -> usize {
        self.dim_hint
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let is_ollama = self.base_url.contains("11434") || self.base_url.ends_with("/api/embeddings");
        let (url, body) = if is_ollama {
            let target = if self.base_url.ends_with("/api/embeddings") {
                self.base_url.clone()
            } else {
                format!("{}/api/embeddings", self.base_url)
            };
            (
                target,
                serde_json::json!({ "model": self.model, "prompt": text }),
            )
        } else {
            let target = if self.base_url.ends_with("/v1/embeddings") {
                self.base_url.clone()
            } else {
                format!("{}/v1/embeddings", self.base_url)
            };
            (
                target,
                serde_json::json!({ "model": self.model, "input": text }),
            )
        };

        let mut req = self.client.post(&url).json(&body);
        if let Some(ref key) = self.api_key {
            req = req.bearer_auth(key);
        }
        let val: serde_json::Value = req.send()?.error_for_status()?.json()?;

        let arr = val
            .get("embedding")
            .or_else(|| {
                val.get("data")
                    .and_then(|d| d.get(0))
                    .and_then(|item| item.get("embedding"))
            })
            .and_then(|e| e.as_array());

        let Some(items) = arr else {
            bail!("Unexpected embedding response format from {}", url);
        };
        let mut vec: Vec<f32> = items
            .iter()
            .filter_map(|v| v.as_f64().map(|f| f as f32))
            .collect();
        let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm > 0.0 {
            for v in &mut vec {
                *v /= norm;
            }
        }
        Ok(vec)
    }
}

/// Serialize `f32` embedding slice into compact little-endian bytes.
pub fn encode_f32_vec(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for &v in vec {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Deserialize little-endian bytes back into an `f32` embedding vector.
pub fn decode_f32_vec(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

/// Cosine similarity between two equal-length `f32` vectors.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom > 0.0 {
        dot / denom
    } else {
        0.0
    }
}

/// Retrieval mode for [`HybridRagEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RagSearchMode {
    Hybrid,
    Bm25,
    Dense,
}

impl RagSearchMode {
    pub fn parse(raw: &str) -> Self {
        match raw.to_lowercase().as_str() {
            "bm25" | "sparse" | "fts" => RagSearchMode::Bm25,
            "dense" | "vector" | "semantic" => RagSearchMode::Dense,
            _ => RagSearchMode::Hybrid,
        }
    }
}

/// Options controlling RAG retrieval and Reciprocal Rank Fusion.
#[derive(Debug, Clone)]
pub struct RagQueryOptions {
    pub limit: usize,
    pub court: Option<String>,
    pub year: Option<i32>,
    pub expand_statutes: bool,
    pub rrf_k: f32,
}

impl Default for RagQueryOptions {
    fn default() -> Self {
        Self {
            limit: 10,
            court: None,
            year: None,
            expand_statutes: true,
            rrf_k: 60.0,
        }
    }
}

/// Ranked chunk result returned by [`HybridRagEngine::search`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RagHit {
    pub chunk_id: String,
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub judgment_date: Option<String>,
    pub section_name: String,
    pub text_snippet: String,
    pub rrf_score: f32,
    pub bm25_rank: Option<usize>,
    pub dense_rank: Option<usize>,
    pub dense_similarity: Option<f32>,
    pub good_law_signal: GoodLawSignal,
    pub expanded_statutes: Vec<String>,
}

#[derive(Debug, Clone)]
struct ChunkRow {
    chunk_id: String,
    doc_id: String,
    title: String,
    court: Option<String>,
    judgment_date_iso: Option<String>,
    section_name: String,
    text: String,
    embedding: Vec<f32>,
}

/// Orchestrates chunk indexing, BM25 retrieval, dense scan, and RRF fusion.
pub struct HybridRagEngine {
    pub embedder: Box<dyn EmbeddingProvider>,
}

impl Default for HybridRagEngine {
    fn default() -> Self {
        Self {
            embedder: Box::new(LocalLegalEmbedder::new()),
        }
    }
}

impl HybridRagEngine {
    pub fn with_embedder(embedder: Box<dyn EmbeddingProvider>) -> Self {
        Self { embedder }
    }

    /// Chunk and embed documents in SQLite (`document_chunks` + `document_chunks_fts`).
    pub fn index_all(
        &self,
        storage: &StorageManager,
        max_chunk_chars: usize,
        force: bool,
    ) -> Result<usize> {
        let docs = storage.get_all_documents(None)?;
        let research = LegalResearchEngine::new();
        let mut indexed = 0usize;

        let mut conn = storage.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;

        if force {
            tx.execute("DELETE FROM document_chunks", [])?;
            tx.execute("DELETE FROM document_chunks_fts", [])?;
        }

        for doc in &docs {
            if !force {
                let exists: i64 = tx.query_row(
                    "SELECT count(*) FROM document_chunks WHERE doc_id = ?1",
                    params![doc.doc_id],
                    |r| r.get(0),
                )?;
                if exists > 0 {
                    continue;
                }
            }
            tx.execute("DELETE FROM document_chunks WHERE doc_id = ?1", params![doc.doc_id])?;
            tx.execute("DELETE FROM document_chunks_fts WHERE doc_id = ?1", params![doc.doc_id])?;

            let chunks = research.chunk_document_for_embeddings(doc, max_chunk_chars, 200);
            for chunk in chunks {
                let emb = self.embedder.embed(&format!("{}\n{}", chunk.title, chunk.text))?;
                let emb_bytes = encode_f32_vec(&emb);
                tx.execute(
                    "INSERT OR REPLACE INTO document_chunks
                     (chunk_id, doc_id, title, court, judgment_date_iso, section_name, chunk_index, text, metadata, embedding)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        chunk.chunk_id,
                        chunk.doc_id,
                        chunk.title,
                        chunk.court,
                        chunk.judgment_date,
                        chunk.section_name,
                        chunk.chunk_index as i64,
                        chunk.text,
                        chunk.metadata.to_string(),
                        emb_bytes,
                    ],
                )?;
                tx.execute(
                    "INSERT INTO document_chunks_fts (chunk_id, doc_id, title, section_name, text)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        chunk.chunk_id,
                        chunk.doc_id,
                        chunk.title,
                        chunk.section_name,
                        chunk.text,
                    ],
                )?;
                indexed += 1;
            }
        }

        tx.commit()?;
        Ok(indexed)
    }

    /// Execute hybrid, BM25-only, or dense-only retrieval over indexed chunks.
    pub fn search(
        &self,
        storage: &StorageManager,
        query: &str,
        mode: RagSearchMode,
        opts: &RagQueryOptions,
    ) -> Result<Vec<RagHit>> {
        let total_chunks: i64 = {
            let conn = storage.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.query_row("SELECT count(*) FROM document_chunks", [], |r| r.get(0))?
        };
        if total_chunks == 0 {
            let _ = self.index_all(storage, 1200, false)?;
        }

        let expanded = expand_search_query(query);
        let expanded_labels: Vec<String> = if opts.expand_statutes {
            expanded
                .applied_mappings
                .iter()
                .map(|m| {
                    format!(
                        "{} {} <-> {} {}",
                        m.query_code, m.query_section, m.equivalent_code, m.equivalent_section
                    )
                })
                .collect()
        } else {
            Vec::new()
        };

        let effective_fts = if opts.expand_statutes {
            expanded.fts_query.clone()
        } else {
            query.to_string()
        };

        let pool_k = (opts.limit * 5).max(30);
        let mut chunk_cache: HashMap<String, ChunkRow> = HashMap::new();
        let mut bm25_ranks: HashMap<String, usize> = HashMap::new();
        let mut dense_ranks: HashMap<String, usize> = HashMap::new();
        let mut dense_sims: HashMap<String, f32> = HashMap::new();

        // 1. Sparse BM25 via document_chunks_fts
        if matches!(mode, RagSearchMode::Hybrid | RagSearchMode::Bm25) {
            let bm25_rows = self.query_bm25(storage, &effective_fts, pool_k, opts)?;
            for (rank, row) in bm25_rows.into_iter().enumerate() {
                let cid = row.chunk_id.clone();
                bm25_ranks.insert(cid.clone(), rank + 1);
                chunk_cache.entry(cid).or_insert(row);
            }
        }

        // 2. Dense cosine scan via document_chunks
        if matches!(mode, RagSearchMode::Hybrid | RagSearchMode::Dense) {
            let q_emb = self.embedder.embed(query)?;
            let candidates = self.load_candidate_chunks(storage, opts)?;
            let mut scored: Vec<(f32, ChunkRow)> = candidates
                .into_iter()
                .map(|row| {
                    let sim = cosine_similarity(&q_emb, &row.embedding);
                    (sim, row)
                })
                .filter(|(sim, _)| *sim > 0.0)
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (rank, (sim, row)) in scored.into_iter().take(pool_k).enumerate() {
                let cid = row.chunk_id.clone();
                dense_ranks.insert(cid.clone(), rank + 1);
                dense_sims.insert(cid.clone(), sim);
                chunk_cache.entry(cid).or_insert(row);
            }
        }

        // 3. Reciprocal Rank Fusion
        let k = opts.rrf_k.max(1.0);
        let mut fused: Vec<(f32, String)> = chunk_cache
            .keys()
            .map(|cid| {
                let mut score = 0.0f32;
                if let Some(&r) = bm25_ranks.get(cid) {
                    score += 1.0 / (k + r as f32);
                }
                if let Some(&r) = dense_ranks.get(cid) {
                    score += 1.0 / (k + r as f32);
                }
                (score, cid.clone())
            })
            .collect();
        fused.sort_by(|a, b| b.0.total_cmp(&a.0));

        // Cache Shepard good-law signals per doc_id
        let mut signal_cache: HashMap<String, GoodLawSignal> = HashMap::new();
        let mut hits = Vec::new();
        for (rrf_score, cid) in fused.into_iter().take(opts.limit) {
            let Some(row) = chunk_cache.remove(&cid) else {
                continue;
            };
            let signal = *signal_cache.entry(row.doc_id.clone()).or_insert_with(|| {
                storage
                    .get_shepard_report(&row.doc_id)
                    .map(|rep| rep.signal)
                    .unwrap_or(GoodLawSignal::Neutral)
            });
            let snippet = truncate_chars(&row.text.replace('\n', " "), 260);
            hits.push(RagHit {
                chunk_id: row.chunk_id,
                doc_id: row.doc_id,
                title: row.title,
                court: row.court,
                judgment_date: row.judgment_date_iso,
                section_name: row.section_name,
                text_snippet: snippet,
                rrf_score: (rrf_score * 10_000.0).round() / 10_000.0,
                bm25_rank: bm25_ranks.get(&cid).copied(),
                dense_rank: dense_ranks.get(&cid).copied(),
                dense_similarity: dense_sims.get(&cid).map(|s| (s * 1000.0).round() / 1000.0),
                good_law_signal: signal,
                expanded_statutes: expanded_labels.clone(),
            });
        }

        Ok(hits)
    }

    fn query_bm25(
        &self,
        storage: &StorageManager,
        fts_query: &str,
        limit: usize,
        opts: &RagQueryOptions,
    ) -> Result<Vec<ChunkRow>> {
        let conn = storage.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut clauses = vec!["document_chunks_fts MATCH ?".to_string()];
        let mut bind: Vec<Value> = vec![Value::Text(fts_query.to_string())];

        if let Some(ref c) = opts.court {
            clauses.push("LOWER(COALESCE(dc.court, '')) LIKE ?".to_string());
            bind.push(Value::Text(format!("%{}%", c.to_lowercase())));
        }
        if let Some(y) = opts.year {
            clauses.push("dc.judgment_date_iso LIKE ?".to_string());
            bind.push(Value::Text(format!("{:04}-%", y)));
        }
        bind.push(Value::Integer(limit as i64));

        let sql = format!(
            "SELECT dc.chunk_id, dc.doc_id, dc.title, dc.court, dc.judgment_date_iso,
                    dc.section_name, dc.text, dc.embedding
             FROM document_chunks_fts f
             JOIN document_chunks dc ON f.chunk_id = dc.chunk_id
             WHERE {}
             ORDER BY bm25(document_chunks_fts)
             LIMIT ?",
            clauses.join(" AND ")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = match stmt.query_map(params_from_iter(bind), |r| {
            let blob: Vec<u8> = r.get(7)?;
            Ok(ChunkRow {
                chunk_id: r.get(0)?,
                doc_id: r.get(1)?,
                title: r.get(2)?,
                court: r.get(3)?,
                judgment_date_iso: r.get(4)?,
                section_name: r.get(5)?,
                text: r.get(6)?,
                embedding: decode_f32_vec(&blob),
            })
        }) {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(_) => Vec::new(),
        };
        Ok(rows)
    }

    fn load_candidate_chunks(
        &self,
        storage: &StorageManager,
        opts: &RagQueryOptions,
    ) -> Result<Vec<ChunkRow>> {
        let conn = storage.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut clauses = vec!["1=1".to_string()];
        let mut bind: Vec<Value> = Vec::new();
        if let Some(ref c) = opts.court {
            clauses.push("LOWER(COALESCE(court, '')) LIKE ?".to_string());
            bind.push(Value::Text(format!("%{}%", c.to_lowercase())));
        }
        if let Some(y) = opts.year {
            clauses.push("judgment_date_iso LIKE ?".to_string());
            bind.push(Value::Text(format!("{:04}-%", y)));
        }
        let sql = format!(
            "SELECT chunk_id, doc_id, title, court, judgment_date_iso, section_name, text, embedding
             FROM document_chunks
             WHERE {}",
            clauses.join(" AND ")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(bind), |r| {
                let blob: Vec<u8> = r.get(7)?;
                Ok(ChunkRow {
                    chunk_id: r.get(0)?,
                    doc_id: r.get(1)?,
                    title: r.get(2)?,
                    court: r.get(3)?,
                    judgment_date_iso: r.get(4)?,
                    section_name: r.get(5)?,
                    text: r.get(6)?,
                    embedding: decode_f32_vec(&blob),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars).collect();
        s.push_str("...");
        s
    }
}
