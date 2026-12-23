//! SQLite database (WAL + FTS5) and filesystem storage management.

use crate::config::StorageConfig;
use crate::doc_parser::{ArgumentItem, DocumentData, PrecedentItem};
use crate::utils::{extract_date_parts, sanitize_path_segment};
use anyhow::{bail, Context, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::warn;

/// File paths written when saving a judgment document.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedPaths {
    pub pdf: Option<String>,
    pub text: Option<String>,
    pub markdown: Option<String>,
    pub json: Option<String>,
}

/// Summary statistics for the local SQLite database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageStats {
    pub total_documents: usize,
    pub total_pdfs: usize,
    pub db_path: String,
    pub queue: HashMap<String, usize>,
    pub manifests: HashMap<String, usize>,
    pub top_courts: Vec<(String, usize)>,
}

/// Result of a lightweight disk-artifact integrity audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub documents: usize,
    pub missing_files: usize,
    pub missing_pdfs: usize,
}

/// Result of a dev-reset operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetResult {
    pub output_dir: String,
    pub db_path: String,
    pub removed_output: bool,
    pub removed_db: bool,
}

/// Summary of an offline corpus re-parsing and optional RAG re-indexing pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReparseReport {
    pub total_checked: usize,
    pub reparsed_from_html: usize,
    pub reparsed_from_text: usize,
    pub rag_chunks_indexed: usize,
}

/// A local SQLite FTS5 search hit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSearchHit {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub judgment_date: Option<String>,
    pub judgment_date_iso: Option<String>,
    pub pdf_path: Option<String>,
    pub matched_snippet: String,
}

/// A row from citation lookup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationMatch {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub judgment_date: Option<String>,
    pub citations: Option<String>,
    pub outcome: Option<String>,
}

/// An edge in the citation graph view.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub judgment_date: Option<String>,
    pub direction: String,
    pub treatment: Option<String>,
}

/// Incoming and outgoing citation graph for a root judgment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationGraph {
    pub root: serde_json::Value,
    pub cites: Vec<GraphNode>,
    pub cited_by: Vec<GraphNode>,
    pub total_cites: usize,
    pub total_cited_by: usize,
}

/// A pending or failed browse manifest entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestRow {
    pub manifest_key: String,
    pub item_type: String,
    pub payload: String,
    pub status: String,
    pub result_count: i64,
    pub error_message: Option<String>,
}

/// A crawl_queue entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueRow {
    pub id: i64,
    pub item_type: String,
    pub key: String,
    pub payload: String,
    pub status: String,
    pub retries: i64,
    pub error_message: Option<String>,
}

/// Manages document file persistence, SQLite WAL state, FTS5 indexing, and citation links.
pub struct StorageManager {
    pub config: StorageConfig,
    pub output_dir: PathBuf,
    pub db_path: PathBuf,
    pub(crate) conn: Mutex<Connection>,
}

impl StorageManager {
    /// Open or initialize the corpus storage directory and SQLite database.
    pub fn open(config: StorageConfig) -> Result<Self> {
        let output_dir = config.output_dir.clone();
        fs::create_dir_all(&output_dir)
            .with_context(|| format!("Failed creating output dir {}", output_dir.display()))?;
        let db_path = config.resolved_db_path();
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let conn = Self::configure_connection(&db_path)?;
        let mgr = Self {
            config,
            output_dir,
            db_path,
            conn: Mutex::new(conn),
        };
        mgr.init_db()?;
        Ok(mgr)
    }

    fn configure_connection(db_path: &Path) -> Result<Connection> {
        let conn = Connection::open(db_path)
            .with_context(|| format!("Failed opening SQLite db {}", db_path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 10000;",
        )?;
        Ok(conn)
    }

    pub(crate) fn init_db(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS crawl_queue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_type TEXT NOT NULL,
                key TEXT UNIQUE NOT NULL,
                payload TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending',
                retries INTEGER DEFAULT 0,
                error_message TEXT,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );
            CREATE INDEX IF NOT EXISTS idx_queue_status ON crawl_queue(status);
            CREATE INDEX IF NOT EXISTS idx_queue_type ON crawl_queue(item_type);
            CREATE INDEX IF NOT EXISTS idx_queue_key ON crawl_queue(key);

            CREATE TABLE IF NOT EXISTS crawl_manifests (
                manifest_key TEXT PRIMARY KEY,
                item_type TEXT NOT NULL,
                payload TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending',
                result_count INTEGER DEFAULT 0,
                error_message TEXT,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );
            CREATE INDEX IF NOT EXISTS idx_manifest_status ON crawl_manifests(status);
            CREATE INDEX IF NOT EXISTS idx_manifest_type ON crawl_manifests(item_type);

            CREATE TABLE IF NOT EXISTS documents (
                doc_id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                court TEXT,
                case_type TEXT,
                case_number TEXT,
                parties TEXT,
                bench TEXT,
                citations TEXT,
                judgment_date TEXT,
                judgment_date_iso TEXT,
                cites_count INTEGER DEFAULT 0,
                cited_by_count INTEGER DEFAULT 0,
                acts TEXT,
                sections TEXT,
                outcome TEXT,
                conclusion TEXT,
                operative_order TEXT,
                issues TEXT,
                precedents TEXT,
                arguments TEXT,
                advocates TEXT,
                connected_cases TEXT,
                pdf_path TEXT,
                text_path TEXT,
                markdown_path TEXT,
                json_path TEXT,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS document_citations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_doc_id TEXT NOT NULL,
                target_doc_id TEXT NOT NULL,
                target_url TEXT,
                relation_type TEXT DEFAULT 'linked',
                treatment TEXT DEFAULT 'cited',
                context TEXT,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                UNIQUE(source_doc_id, target_doc_id, relation_type)
            );
            CREATE INDEX IF NOT EXISTS idx_citations_source ON document_citations(source_doc_id);
            CREATE INDEX IF NOT EXISTS idx_citations_target ON document_citations(target_doc_id);

            CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts USING fts5(
                doc_id UNINDEXED,
                title,
                court,
                content,
                tokenize = 'porter unicode61'
            );

            CREATE TABLE IF NOT EXISTS document_chunks (
                chunk_id TEXT PRIMARY KEY,
                doc_id TEXT NOT NULL,
                title TEXT NOT NULL,
                court TEXT,
                judgment_date_iso TEXT,
                section_name TEXT NOT NULL,
                chunk_index INTEGER NOT NULL,
                text TEXT NOT NULL,
                metadata TEXT,
                embedding BLOB NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_chunks_doc_id ON document_chunks(doc_id);

            CREATE VIRTUAL TABLE IF NOT EXISTS document_chunks_fts USING fts5(
                chunk_id UNINDEXED,
                doc_id UNINDEXED,
                title,
                section_name,
                text,
                tokenize = 'porter unicode61'
            );

            CREATE TABLE IF NOT EXISTS document_syntheses (
                doc_id TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                synthesis_json TEXT NOT NULL,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );",
        )?;

        Self::ensure_document_columns(&conn)?;
        Self::ensure_citation_columns(&conn)?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_docs_court ON documents(court);
             CREATE INDEX IF NOT EXISTS idx_docs_date ON documents(judgment_date);
             CREATE INDEX IF NOT EXISTS idx_docs_date_iso ON documents(judgment_date_iso);",
        )?;
        Ok(())
    }

    fn ensure_citation_columns(conn: &Connection) -> Result<()> {
        let mut stmt = conn.prepare("PRAGMA table_info(document_citations)")?;
        let existing: HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        if !existing.contains("treatment") {
            conn.execute("ALTER TABLE document_citations ADD COLUMN treatment TEXT DEFAULT 'cited';", [])?;
        }
        if !existing.contains("context") {
            conn.execute("ALTER TABLE document_citations ADD COLUMN context TEXT;", [])?;
        }
        Ok(())
    }

    fn ensure_document_columns(conn: &Connection) -> Result<()> {
        let mut stmt = conn.prepare("PRAGMA table_info(documents)")?;
        let existing: HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        let columns = [
            ("case_type", "TEXT"),
            ("case_number", "TEXT"),
            ("parties", "TEXT"),
            ("judgment_date_iso", "TEXT"),
            ("acts", "TEXT"),
            ("sections", "TEXT"),
            ("outcome", "TEXT"),
            ("conclusion", "TEXT"),
            ("operative_order", "TEXT"),
            ("issues", "TEXT"),
            ("precedents", "TEXT"),
            ("arguments", "TEXT"),
            ("advocates", "TEXT"),
            ("connected_cases", "TEXT"),
        ];
        for (name, ty) in columns {
            if !existing.contains(name) {
                conn.execute(&format!("ALTER TABLE documents ADD COLUMN {} {};", name, ty), [])?;
            }
        }
        Ok(())
    }

    // ---------- Queue & Manifest Methods ----------

    pub fn enqueue_item(&self, item_type: &str, key: &str, payload: &serde_json::Value) -> Result<bool> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let rows = conn.execute(
            "INSERT INTO crawl_queue (item_type, key, payload, status)
             VALUES (?1, ?2, ?3, 'pending')
             ON CONFLICT(key) DO NOTHING",
            params![item_type, key, payload.to_string()],
        )?;
        Ok(rows > 0)
    }

    pub fn is_document_crawled(&self, doc_id: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let found: Option<i64> = conn
            .query_row("SELECT 1 FROM documents WHERE doc_id = ?1", params![doc_id], |r| r.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    pub fn mark_queue_item(&self, key: &str, status: &str, error_message: Option<&str>) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE crawl_queue
             SET status = ?1, error_message = ?2, updated_at = CURRENT_TIMESTAMP
             WHERE key = ?3",
            params![status, error_message, key],
        )?;
        Ok(())
    }

    pub fn enqueue_manifest(&self, manifest_key: &str, item_type: &str, payload: &serde_json::Value) -> Result<bool> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let rows = conn.execute(
            "INSERT INTO crawl_manifests (manifest_key, item_type, payload, status)
             VALUES (?1, ?2, ?3, 'pending')
             ON CONFLICT(manifest_key) DO NOTHING",
            params![manifest_key, item_type, payload.to_string()],
        )?;
        Ok(rows > 0)
    }

    pub fn get_pending_manifests(&self) -> Result<Vec<ManifestRow>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT manifest_key, item_type, payload, status, result_count, error_message
             FROM crawl_manifests
             WHERE status IN ('pending', 'failed')
             ORDER BY created_at ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ManifestRow {
                    manifest_key: r.get(0)?,
                    item_type: r.get(1)?,
                    payload: r.get(2)?,
                    status: r.get(3)?,
                    result_count: r.get(4)?,
                    error_message: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn mark_manifest(
        &self,
        manifest_key: &str,
        status: &str,
        result_count: usize,
        error_message: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE crawl_manifests
             SET status = ?1, result_count = ?2, error_message = ?3, updated_at = CURRENT_TIMESTAMP
             WHERE manifest_key = ?4",
            params![status, result_count as i64, error_message, manifest_key],
        )?;
        Ok(())
    }

    pub fn update_manifest_payload(&self, manifest_key: &str, payload: &serde_json::Value) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE crawl_manifests SET payload = ?1, updated_at = CURRENT_TIMESTAMP WHERE manifest_key = ?2",
            params![payload.to_string(), manifest_key],
        )?;
        Ok(())
    }

    /// Return failed queue rows eligible for retry (`retries < max_retries`).
    pub fn get_failed_queue_items(
        &self,
        item_type: Option<&str>,
        max_retries: i64,
        limit: usize,
    ) -> Result<Vec<QueueRow>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let rows = if let Some(it) = item_type {
            let mut stmt = conn.prepare(
                "SELECT id, item_type, key, payload, status, retries, error_message
                 FROM crawl_queue
                 WHERE status = 'failed' AND item_type = ?1 AND retries < ?2
                 ORDER BY updated_at ASC
                 LIMIT ?3",
            )?;
            let out = stmt
                .query_map(params![it, max_retries, limit as i64], |r| {
                    Ok(QueueRow {
                        id: r.get(0)?,
                        item_type: r.get(1)?,
                        key: r.get(2)?,
                        payload: r.get(3)?,
                        status: r.get(4)?,
                        retries: r.get(5)?,
                        error_message: r.get(6)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            out
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, item_type, key, payload, status, retries, error_message
                 FROM crawl_queue
                 WHERE status = 'failed' AND retries < ?1
                 ORDER BY updated_at ASC
                 LIMIT ?2",
            )?;
            let out = stmt
                .query_map(params![max_retries, limit as i64], |r| {
                    Ok(QueueRow {
                        id: r.get(0)?,
                        item_type: r.get(1)?,
                        key: r.get(2)?,
                        payload: r.get(3)?,
                        status: r.get(4)?,
                        retries: r.get(5)?,
                        error_message: r.get(6)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            out
        };
        Ok(rows)
    }

    /// Return failed browse manifests eligible for retry.
    pub fn get_failed_manifests(&self, limit: usize) -> Result<Vec<ManifestRow>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT manifest_key, item_type, payload, status, result_count, error_message
             FROM crawl_manifests
             WHERE status = 'failed'
             ORDER BY updated_at ASC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(ManifestRow {
                    manifest_key: r.get(0)?,
                    item_type: r.get(1)?,
                    payload: r.get(2)?,
                    status: r.get(3)?,
                    result_count: r.get(4)?,
                    error_message: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Record a retry attempt on a `crawl_queue` row, incrementing `retries`.
    pub fn record_queue_retry(
        &self,
        key: &str,
        status: &str,
        error_message: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "UPDATE crawl_queue
             SET status = ?1, retries = retries + 1, error_message = ?2, updated_at = CURRENT_TIMESTAMP
             WHERE key = ?3",
            params![status, error_message, key],
        )?;
        Ok(())
    }

    /// Reset eligible failed queue items and/or failed manifests back to `'pending'`.
    pub fn reset_failed_items(
        &self,
        reset_docs: bool,
        reset_manifests: bool,
        max_retries: i64,
    ) -> Result<(usize, usize)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let docs_updated = if reset_docs {
            conn.execute(
                "UPDATE crawl_queue
                 SET status = 'pending', retries = retries + 1, error_message = NULL, updated_at = CURRENT_TIMESTAMP
                 WHERE status = 'failed' AND retries < ?1",
                params![max_retries],
            )?
        } else {
            0
        };
        let manifests_updated = if reset_manifests {
            conn.execute(
                "UPDATE crawl_manifests
                 SET status = 'pending', error_message = NULL, updated_at = CURRENT_TIMESTAMP
                 WHERE status = 'failed'",
                [],
            )?
        } else {
            0
        };
        Ok((docs_updated, manifests_updated))
    }

    // ---------- Directory & Document Persistence ----------

    /// Compute and create the storage directory for a document with path-traversal protection.
    pub fn get_doc_dir(
        &self,
        doc_id: &str,
        court_folder: Option<&str>,
        year_folder: Option<&str>,
        judgment_date: Option<&str>,
    ) -> Result<PathBuf> {
        let clean_doc_id = sanitize_path_segment(Some(doc_id), "doc");
        let court_clean = sanitize_path_segment(court_folder.or(Some("general")), "general");
        let year_clean = sanitize_path_segment(year_folder.or(Some("all")), "all");

        let mut rel = if self.config.organize_by_judgment_month {
            if let Some((y, m, _)) = extract_date_parts(judgment_date) {
                PathBuf::from(&court_clean).join(y).join(m)
            } else {
                PathBuf::from(&court_clean).join(&year_clean)
            }
        } else if self.config.organize_by_judgment_date {
            if let Some((y, m, d)) = extract_date_parts(judgment_date) {
                PathBuf::from(&court_clean).join(y).join(m).join(d)
            } else {
                PathBuf::from(&court_clean).join(&year_clean)
            }
        } else {
            PathBuf::from(&court_clean).join(&year_clean)
        };

        if self.config.per_doc_subdir {
            rel = rel.join(clean_doc_id);
        }

        fs::create_dir_all(&self.output_dir)?;
        let base_dir = fs::canonicalize(&self.output_dir)?;
        let doc_dir = base_dir.join(&rel);
        fs::create_dir_all(&doc_dir)?;
        let resolved = fs::canonicalize(&doc_dir)?;
        if !resolved.starts_with(&base_dir) {
            bail!(
                "Path traversal detected: {} is outside {}",
                resolved.display(),
                base_dir.display()
            );
        }
        Ok(resolved)
    }

    /// Persist a judgment's files to disk and index metadata, FTS5 content, and citations in SQLite.
    pub fn save_document(
        &self,
        doc_data: &DocumentData,
        court_folder: Option<&str>,
        year_folder: Option<&str>,
        pdf_source_path: Option<&Path>,
    ) -> Result<SavedPaths> {
        let doc_dir = self.get_doc_dir(
            &doc_data.doc_id,
            court_folder.or(doc_data.court.as_deref()),
            year_folder,
            doc_data.judgment_date.as_deref(),
        )?;

        let mut saved = SavedPaths::default();

        if self.config.save_text && !doc_data.clean_text.is_empty() {
            let p = doc_dir.join(format!("{}.txt", doc_data.doc_id));
            fs::write(&p, &doc_data.clean_text)?;
            saved.text = Some(p.to_string_lossy().to_string());
        }
        if self.config.save_markdown && !doc_data.markdown_text.is_empty() {
            let p = doc_dir.join(format!("{}.md", doc_data.doc_id));
            fs::write(&p, &doc_data.markdown_text)?;
            saved.markdown = Some(p.to_string_lossy().to_string());
        }
        if self.config.save_raw_html {
            if let Some(ref html) = doc_data.raw_html {
                let p = doc_dir.join(format!("{}.html", doc_data.doc_id));
                fs::write(&p, html)?;
            }
        }
        if self.config.save_json {
            let p = doc_dir.join(format!("{}.json", doc_data.doc_id));
            let mut meta = doc_data.clone();
            meta.raw_html = None;
            fs::write(&p, serde_json::to_string_pretty(&meta)?)?;
            saved.json = Some(p.to_string_lossy().to_string());
        }
        if doc_data.pdf_downloaded {
            if let Some(ref fname) = doc_data.pdf_filename {
                let target_pdf = doc_dir.join(fname);
                if let Some(src) = pdf_source_path {
                    if src.exists() {
                        let src_canon = fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
                        let dst_canon = fs::canonicalize(&target_pdf).unwrap_or_else(|_| target_pdf.clone());
                        if src_canon != dst_canon && fs::rename(&src_canon, &target_pdf).is_err() {
                            fs::copy(&src_canon, &target_pdf)?;
                            let _ = fs::remove_file(&src_canon);
                        }
                    }
                }
                saved.pdf = Some(target_pdf.to_string_lossy().to_string());
            }
        }

        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;

        tx.execute(
            "INSERT INTO documents (
                doc_id, url, title, court, case_type, case_number, parties, bench, citations,
                judgment_date, judgment_date_iso, cites_count, cited_by_count, acts, sections, outcome,
                conclusion, operative_order, issues, precedents, arguments, advocates, connected_cases,
                pdf_path, text_path, markdown_path, json_path
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
                ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                ?17, ?18, ?19, ?20, ?21, ?22, ?23,
                ?24, ?25, ?26, ?27
             ) ON CONFLICT(doc_id) DO UPDATE SET
                title = excluded.title,
                court = excluded.court,
                case_type = excluded.case_type,
                case_number = excluded.case_number,
                parties = excluded.parties,
                bench = excluded.bench,
                citations = excluded.citations,
                judgment_date = excluded.judgment_date,
                judgment_date_iso = excluded.judgment_date_iso,
                cites_count = excluded.cites_count,
                cited_by_count = excluded.cited_by_count,
                acts = excluded.acts,
                sections = excluded.sections,
                outcome = excluded.outcome,
                conclusion = excluded.conclusion,
                operative_order = excluded.operative_order,
                issues = excluded.issues,
                precedents = excluded.precedents,
                arguments = excluded.arguments,
                advocates = excluded.advocates,
                connected_cases = excluded.connected_cases,
                pdf_path = COALESCE(excluded.pdf_path, documents.pdf_path),
                text_path = COALESCE(excluded.text_path, documents.text_path),
                markdown_path = COALESCE(excluded.markdown_path, documents.markdown_path),
                json_path = COALESCE(excluded.json_path, documents.json_path)",
            params![
                doc_data.doc_id,
                doc_data.url,
                doc_data.title,
                doc_data.court,
                doc_data.case_type,
                doc_data.case_number,
                doc_data.parties,
                doc_data.bench,
                doc_data.citations,
                doc_data.judgment_date,
                doc_data.judgment_date_iso,
                doc_data.cites_count as i64,
                doc_data.cited_by_count as i64,
                serde_json::to_string(&doc_data.acts)?,
                serde_json::to_string(&doc_data.sections)?,
                doc_data.outcome,
                doc_data.conclusion,
                doc_data.operative_order,
                serde_json::to_string(&doc_data.issues)?,
                serde_json::to_string(&doc_data.precedents_analyzed)?,
                serde_json::to_string(&doc_data.arguments)?,
                serde_json::to_string(&doc_data.advocates)?,
                serde_json::to_string(&doc_data.connected_cases)?,
                saved.pdf,
                saved.text,
                saved.markdown,
                saved.json,
            ],
        )?;

        tx.execute("DELETE FROM documents_fts WHERE doc_id = ?1", params![doc_data.doc_id])?;
        tx.execute(
            "INSERT INTO documents_fts (doc_id, title, court, content) VALUES (?1, ?2, ?3, ?4)",
            params![
                doc_data.doc_id,
                doc_data.title,
                doc_data.court.as_deref().unwrap_or(""),
                doc_data.clean_text
            ],
        )?;

        tx.execute(
            "DELETE FROM document_citations WHERE source_doc_id = ?1",
            params![doc_data.doc_id],
        )?;
        let mut edge_map: HashMap<String, (String, String, Option<String>)> = HashMap::new();
        for p in &doc_data.precedents_analyzed {
            let Some(ref target_id) = p.doc_id else {
                continue;
            };
            let url = p
                .url
                .clone()
                .unwrap_or_else(|| format!("/doc/{}/", target_id));
            let tr = p
                .treatment
                .as_deref()
                .unwrap_or("cited")
                .to_lowercase();
            let ctx = p.context.clone();
            match edge_map.get(target_id) {
                Some((_, existing_tr, _))
                    if crate::shepard::treatment_priority(existing_tr)
                        >= crate::shepard::treatment_priority(&tr) => {}
                _ => {
                    edge_map.insert(target_id.clone(), (url, tr, ctx));
                }
            }
        }
        for (target_id, target_url) in doc_data.cited_doc_ids.iter().zip(doc_data.cited_urls.iter()) {
            edge_map
                .entry(target_id.clone())
                .or_insert_with(|| (target_url.clone(), "cited".to_string(), None));
        }
        for (target_id, (target_url, treatment, context)) in edge_map {
            tx.execute(
                "INSERT OR REPLACE INTO document_citations (source_doc_id, target_doc_id, target_url, relation_type, treatment, context)
                 VALUES (?1, ?2, ?3, 'linked', ?4, ?5)",
                params![doc_data.doc_id, target_id, target_url, treatment, context],
            )?;
        }

        tx.commit()?;
        Ok(saved)
    }

    /// Compute a Shepardizing precedent treatment rollup report for `doc_id`.
    pub fn get_shepard_report(&self, doc_id: &str) -> Result<crate::shepard::ShepardReport> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let (title, court, bench): (String, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT title, court, bench FROM documents WHERE doc_id = ?1",
                params![doc_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .unwrap_or_else(|| (format!("Document {}", doc_id), None, None));

        let mut stmt = conn.prepare(
            "SELECT c.source_doc_id,
                    COALESCE(d.title, 'Document #' || c.source_doc_id),
                    d.court, d.bench, d.judgment_date, d.judgment_date_iso,
                    COALESCE(c.treatment, 'cited'), c.context
             FROM document_citations c
             LEFT JOIN documents d ON c.source_doc_id = d.doc_id
             WHERE c.target_doc_id = ?1",
        )?;
        let incoming: Vec<crate::shepard::RawIncomingEdge> = stmt
            .query_map(params![doc_id], |r| {
                Ok(crate::shepard::RawIncomingEdge {
                    source_doc_id: r.get(0)?,
                    title: r.get(1)?,
                    court: r.get(2)?,
                    bench: r.get(3)?,
                    judgment_date: r.get(4)?,
                    judgment_date_iso: r.get(5)?,
                    treatment: r.get(6)?,
                    context: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        Ok(crate::shepard::build_shepard_report(
            doc_id,
            &title,
            court.as_deref(),
            bench.as_deref(),
            incoming,
        ))
    }

    fn row_to_document_data(conn: &Connection, row: &Row) -> rusqlite::Result<DocumentData> {
        let doc_id: String = row.get("doc_id")?;
        let json_path: Option<String> = row.get("json_path")?;
        if let Some(ref jp) = json_path {
            if Path::new(jp).is_file() {
                if let Ok(content) = fs::read_to_string(jp) {
                    if let Ok(parsed) = serde_json::from_str::<DocumentData>(&content) {
                        return Ok(parsed);
                    }
                }
            }
        }

        let text_path: Option<String> = row.get("text_path")?;
        let mut clean_text = String::new();
        if let Some(ref tp) = text_path {
            if Path::new(tp).is_file() {
                clean_text = fs::read_to_string(tp).unwrap_or_default();
            }
        }
        if clean_text.is_empty() {
            clean_text = conn
                .query_row(
                    "SELECT content FROM documents_fts WHERE doc_id = ?1",
                    params![doc_id],
                    |r| r.get::<_, String>(0),
                )
                .unwrap_or_default();
        }
        let title: String = row.get("title")?;
        let operative_order: Option<String> = row.get("operative_order")?;
        let acts_raw: Option<String> = row.get("acts")?;
        if clean_text.is_empty() {
            clean_text = format!(
                "{}\n{}\n{}",
                title,
                operative_order.as_deref().unwrap_or(""),
                acts_raw.as_deref().unwrap_or("")
            );
        }

        let markdown_path: Option<String> = row.get("markdown_path")?;
        let markdown_text = markdown_path
            .as_deref()
            .filter(|p| Path::new(p).is_file())
            .and_then(|p| fs::read_to_string(p).ok())
            .unwrap_or_default();

        let pdf_path: Option<String> = row.get("pdf_path")?;
        let pdf_filename = pdf_path
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .map(|n| n.to_string_lossy().to_string());

        let parse_vec_str = |raw: Option<String>| -> Vec<String> {
            raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
        };
        let precedents_raw: Option<String> = row.get("precedents")?;
        let precedents_analyzed: Vec<PrecedentItem> = precedents_raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let args_raw: Option<String> = row.get("arguments")?;
        let arguments: Vec<ArgumentItem> = args_raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        Ok(DocumentData {
            url: row.get::<_, String>("url")?,
            doc_id,
            title,
            court: row.get("court")?,
            case_type: row.get("case_type")?,
            case_number: row.get("case_number")?,
            parties: row.get("parties")?,
            bench: row.get("bench")?,
            citations: row.get("citations")?,
            judgment_date: row.get("judgment_date")?,
            judgment_date_iso: row.get("judgment_date_iso")?,
            cites_count: row.get::<_, Option<i64>>("cites_count")?.unwrap_or(0).max(0) as usize,
            cited_by_count: row.get::<_, Option<i64>>("cited_by_count")?.unwrap_or(0).max(0) as usize,
            acts: parse_vec_str(acts_raw),
            sections: parse_vec_str(row.get("sections")?),
            outcome: row.get("outcome")?,
            conclusion: row.get("conclusion")?,
            operative_order,
            issues: parse_vec_str(row.get("issues")?),
            precedents_analyzed,
            arguments,
            advocates: parse_vec_str(row.get("advocates")?),
            connected_cases: parse_vec_str(row.get("connected_cases")?),
            clean_text,
            markdown_text,
            raw_html: None,
            cited_doc_ids: Vec::new(),
            cited_urls: Vec::new(),
            pdf_downloaded: pdf_path.is_some(),
            pdf_filename,
        })
    }

    pub fn get_document_data(&self, doc_id: &str) -> Result<Option<DocumentData>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let doc = conn
            .query_row("SELECT * FROM documents WHERE doc_id = ?1", params![doc_id], |r| {
                Self::row_to_document_data(&conn, r)
            })
            .optional()?;
        Ok(doc)
    }

    /// Retrieve stored documents in a single database lock/connection.
    pub fn get_all_documents(&self, limit: Option<usize>) -> Result<Vec<DocumentData>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut docs = Vec::new();
        if let Some(lim) = limit {
            let mut stmt = conn.prepare("SELECT * FROM documents ORDER BY created_at DESC LIMIT ?1")?;
            let iter = stmt.query_map(params![lim as i64], |r| Self::row_to_document_data(&conn, r))?;
            for item in iter {
                docs.push(item?);
            }
        } else {
            let mut stmt = conn.prepare("SELECT * FROM documents ORDER BY created_at DESC")?;
            let iter = stmt.query_map([], |r| Self::row_to_document_data(&conn, r))?;
            for item in iter {
                docs.push(item?);
            }
        }
        Ok(docs)
    }

    pub fn lookup_by_citation(&self, citation: &str, limit: usize) -> Result<Vec<CitationMatch>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let pattern = format!("%{}%", citation.trim());
        let mut stmt = conn.prepare(
            "SELECT doc_id, title, court, judgment_date, citations, outcome
             FROM documents
             WHERE citations LIKE ?1 OR precedents LIKE ?1 OR title LIKE ?1
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![pattern, limit as i64], |r| {
                Ok(CitationMatch {
                    doc_id: r.get(0)?,
                    title: r.get(1)?,
                    court: r.get(2)?,
                    judgment_date: r.get(3)?,
                    citations: r.get(4)?,
                    outcome: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_citation_graph(&self, doc_id: &str) -> Result<CitationGraph> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut out_stmt = conn.prepare(
            "SELECT c.target_doc_id, COALESCE(d.title, 'Document #' || c.target_doc_id),
                    d.court, d.judgment_date, c.treatment
             FROM document_citations c
             LEFT JOIN documents d ON c.target_doc_id = d.doc_id
             WHERE c.source_doc_id = ?1",
        )?;
        let cites = out_stmt
            .query_map(params![doc_id], |r| {
                Ok(GraphNode {
                    doc_id: r.get(0)?,
                    title: r.get(1)?,
                    court: r.get(2)?,
                    judgment_date: r.get(3)?,
                    direction: "outgoing".to_string(),
                    treatment: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut in_stmt = conn.prepare(
            "SELECT c.source_doc_id, COALESCE(d.title, 'Document #' || c.source_doc_id),
                    d.court, d.judgment_date, c.treatment
             FROM document_citations c
             LEFT JOIN documents d ON c.source_doc_id = d.doc_id
             WHERE c.target_doc_id = ?1",
        )?;
        let cited_by = in_stmt
            .query_map(params![doc_id], |r| {
                Ok(GraphNode {
                    doc_id: r.get(0)?,
                    title: r.get(1)?,
                    court: r.get(2)?,
                    judgment_date: r.get(3)?,
                    direction: "incoming".to_string(),
                    treatment: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let root = conn
            .query_row(
                "SELECT doc_id, title, court, judgment_date FROM documents WHERE doc_id = ?1",
                params![doc_id],
                |r| {
                    Ok(serde_json::json!({
                        "doc_id": r.get::<_, String>(0)?,
                        "title": r.get::<_, String>(1)?,
                        "court": r.get::<_, Option<String>>(2)?,
                        "judgment_date": r.get::<_, Option<String>>(3)?,
                    }))
                },
            )
            .optional()?
            .unwrap_or_else(|| serde_json::json!({ "doc_id": doc_id, "title": format!("Document {}", doc_id) }));

        let total_cites = cites.len();
        let total_cited_by = cited_by.len();
        Ok(CitationGraph {
            root,
            cites,
            cited_by,
            total_cites,
            total_cited_by,
        })
    }

    pub fn get_related_cases(&self, doc_id: &str, limit: usize) -> Result<Vec<serde_json::Value>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT d.doc_id, d.title, d.court, d.judgment_date, c.target_url
             FROM document_citations c
             JOIN documents d ON d.doc_id = c.target_doc_id
             WHERE c.source_doc_id = ?1
             ORDER BY COALESCE(d.judgment_date_iso, d.judgment_date) DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![doc_id, limit as i64], |r| {
                Ok(serde_json::json!({
                    "doc_id": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "court": r.get::<_, Option<String>>(2)?,
                    "judgment_date": r.get::<_, Option<String>>(3)?,
                    "target_url": r.get::<_, Option<String>>(4)?,
                }))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Search downloaded judgments offline via SQLite FTS5 with indexed ISO date filtering
    /// and optional IPC/CrPC/IEA <-> BNS/BNSS/BSA query expansion.
    #[allow(clippy::too_many_arguments)]
    pub fn search_local_docs(
        &self,
        query: &str,
        limit: usize,
        court: Option<&str>,
        year: Option<i32>,
        date_from: Option<&str>,
        date_to: Option<&str>,
        expand_statutes: bool,
    ) -> Result<Vec<LocalSearchHit>> {
        let effective_query = if expand_statutes {
            crate::statute_mapper::expand_search_query(query).fts_query
        } else {
            query.to_string()
        };
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut clauses = vec!["documents_fts MATCH ?".to_string()];
        let mut bind: Vec<Value> = vec![Value::Text(effective_query)];

        if let Some(c) = court {
            clauses.push("LOWER(COALESCE(d.court, '')) LIKE ?".to_string());
            bind.push(Value::Text(format!("%{}%", c.to_lowercase())));
        }
        if let Some(y) = year {
            clauses.push("(d.judgment_date_iso LIKE ? OR d.judgment_date LIKE ?)".to_string());
            bind.push(Value::Text(format!("{:04}-%", y)));
            bind.push(Value::Text(format!("%{}%", y)));
        }
        if let Some(df) = date_from {
            clauses.push("d.judgment_date_iso IS NOT NULL AND d.judgment_date_iso >= ?".to_string());
            bind.push(Value::Text(df.to_string()));
        }
        if let Some(dt) = date_to {
            clauses.push("d.judgment_date_iso IS NOT NULL AND d.judgment_date_iso <= ?".to_string());
            bind.push(Value::Text(dt.to_string()));
        }
        bind.push(Value::Integer(limit as i64));

        let sql = format!(
            "SELECT d.doc_id, d.title, d.court, d.judgment_date, d.judgment_date_iso, d.pdf_path,
                    snippet(documents_fts, 3, '[', ']', '...', 25) AS matched_snippet
             FROM documents_fts f
             JOIN documents d ON f.doc_id = d.doc_id
             WHERE {}
             ORDER BY bm25(documents_fts)
             LIMIT ?",
            clauses.join(" AND ")
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = match stmt.query_map(params_from_iter(bind), |r| {
            Ok(LocalSearchHit {
                doc_id: r.get(0)?,
                title: r.get(1)?,
                court: r.get(2)?,
                judgment_date: r.get(3)?,
                judgment_date_iso: r.get(4)?,
                pdf_path: r.get(5)?,
                matched_snippet: r.get(6)?,
            })
        }) {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                warn!("FTS query error for '{}': {}", query, e);
                Vec::new()
            }
        };
        Ok(rows)
    }

    pub fn get_stats(&self) -> Result<StorageStats> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let total_documents: usize = conn.query_row("SELECT count(*) FROM documents", [], |r| r.get::<_, i64>(0))? as usize;
        let total_pdfs: usize = conn.query_row(
            "SELECT count(*) FROM documents WHERE pdf_path IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0),
        )? as usize;

        let mut queue = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT status, count(*) FROM crawl_queue GROUP BY status")?;
            for r in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize)))? {
                let (k, v) = r?;
                queue.insert(k, v);
            }
        }
        let mut manifests = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT status, count(*) FROM crawl_manifests GROUP BY status")?;
            for r in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize)))? {
                let (k, v) = r?;
                manifests.insert(k, v);
            }
        }
        let mut top_courts = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT COALESCE(court, 'Unknown'), count(*) FROM documents GROUP BY court ORDER BY count(*) DESC LIMIT 10",
            )?;
            for r in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize)))? {
                top_courts.push(r?);
            }
        }

        let db_resolved = fs::canonicalize(&self.db_path)
            .unwrap_or_else(|_| self.db_path.clone())
            .display()
            .to_string();

        Ok(StorageStats {
            total_documents,
            total_pdfs,
            db_path: db_resolved,
            queue,
            manifests,
            top_courts,
        })
    }

    pub fn export_jsonl(&self, output_path: &Path) -> Result<usize> {
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let docs = self.get_all_documents(None)?;
        let file = fs::File::create(output_path)?;
        let mut writer = BufWriter::new(file);
        for doc in &docs {
            writeln!(writer, "{}", serde_json::to_string(doc)?)?;
        }
        writer.flush()?;
        Ok(docs.len())
    }

    /// Stream all document rows to CSV without materializing the entire table into RAM.
    pub fn export_csv(&self, output_path: &Path) -> Result<usize> {
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT * FROM documents ORDER BY created_at ASC")?;
        let col_names: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
        let col_count = col_names.len();

        let mut rows = stmt.query([])?;
        let mut count = 0usize;
        let mut wtr = csv::Writer::from_path(output_path)?;

        while let Some(row) = rows.next()? {
            if count == 0 {
                wtr.write_record(&col_names)?;
            }
            let mut record = Vec::with_capacity(col_count);
            for i in 0..col_count {
                let val_str = match row.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => String::new(),
                    rusqlite::types::ValueRef::Integer(n) => n.to_string(),
                    rusqlite::types::ValueRef::Real(f) => f.to_string(),
                    rusqlite::types::ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).to_string(),
                    rusqlite::types::ValueRef::Blob(bytes) => format!("<blob {} bytes>", bytes.len()),
                };
                record.push(val_str);
            }
            wtr.write_record(&record)?;
            count += 1;
        }
        wtr.flush()?;
        Ok(count)
    }

    pub fn export_embeddings_corpus(&self, output_path: &Path, max_chunk_chars: usize) -> Result<usize> {
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let engine = crate::ai_research::LegalResearchEngine::default();
        let docs = self.get_all_documents(None)?;
        let file = fs::File::create(output_path)?;
        let mut writer = BufWriter::new(file);
        let mut total = 0usize;
        for doc in &docs {
            let chunks = engine.chunk_document_for_embeddings(doc, max_chunk_chars, 200);
            for chunk in chunks {
                writeln!(writer, "{}", serde_json::to_string(&chunk)?)?;
                total += 1;
            }
        }
        writer.flush()?;
        Ok(total)
    }

    pub fn audit_integrity(&self) -> Result<AuditReport> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT pdf_path, text_path, markdown_path, json_path FROM documents")?;
        let mut documents = 0usize;
        let mut missing_files = 0usize;
        let mut missing_pdfs = 0usize;

        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            documents += 1;
            for i in 0..4 {
                let p: Option<String> = r.get(i)?;
                if let Some(path) = p {
                    if !Path::new(&path).exists() {
                        missing_files += 1;
                        if i == 0 {
                            missing_pdfs += 1;
                        }
                    }
                }
            }
        }
        Ok(AuditReport {
            documents,
            missing_files,
            missing_pdfs,
        })
    }

    /// Persist a paragraph-grounded LLM synthesis in `document_syntheses`.
    pub fn save_synthesis(&self, syn: &crate::llm::GroundedSynthesis) -> Result<()> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let json_str = serde_json::to_string(syn)?;
        conn.execute(
            "INSERT INTO document_syntheses (doc_id, provider, model, synthesis_json, created_at)
             VALUES (?1, ?2, ?3, ?4, CURRENT_TIMESTAMP)
             ON CONFLICT(doc_id) DO UPDATE SET
                provider = excluded.provider,
                model = excluded.model,
                synthesis_json = excluded.synthesis_json,
                created_at = CURRENT_TIMESTAMP",
            params![syn.doc_id, syn.provider, syn.model, json_str],
        )?;
        Ok(())
    }

    /// Load a previously saved [`crate::llm::GroundedSynthesis`] for `doc_id`.
    pub fn get_synthesis(&self, doc_id: &str) -> Result<Option<crate::llm::GroundedSynthesis>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw: Option<String> = conn
            .query_row(
                "SELECT synthesis_json FROM document_syntheses WHERE doc_id = ?1",
                params![doc_id],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    /// Offline re-parsing and re-indexing over saved HTML (when raw Indian Kanoon markup exists)
    /// or plain-text metadata fallback, refreshing FTS5, Shepard edges, and optionally RAG chunks.
    pub fn reparse_corpus(
        &self,
        doc_id_filter: Option<&str>,
        reindex_rag: bool,
    ) -> Result<ReparseReport> {
        let docs = if let Some(id) = doc_id_filter {
            match self.get_document_data(id)? {
                Some(d) => vec![d],
                None => bail!("Document '{}' not found in local storage", id),
            }
        } else {
            self.get_all_documents(None)?
        };

        let parser = crate::doc_parser::DocumentParser::default();
        let mut report = ReparseReport {
            total_checked: docs.len(),
            ..Default::default()
        };

        for doc in docs {
            let stored_paths: (Option<String>, Option<String>) = {
                let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
                conn.query_row(
                    "SELECT json_path, text_path FROM documents WHERE doc_id = ?1",
                    params![doc.doc_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .unwrap_or((None, None))
            };

            let doc_dir = stored_paths
                .0
                .as_deref()
                .or(stored_paths.1.as_deref())
                .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
                .unwrap_or_else(|| {
                    self.get_doc_dir(
                        &doc.doc_id,
                        doc.court.as_deref(),
                        None,
                        doc.judgment_date.as_deref(),
                    )
                    .unwrap_or_else(|_| self.output_dir.clone())
                });

            let html_path = doc_dir.join(format!("{}.html", doc.doc_id));
            let mut used_raw_html = false;
            let mut updated = if html_path.is_file() {
                if let Ok(html) = fs::read_to_string(&html_path) {
                    if html.contains("class=\"doc_title\"") || html.contains("class=\"judgments\"") {
                        used_raw_html = true;
                        let mut parsed = parser.parse_html_content(&doc.doc_id, &html, true);
                        parsed.pdf_downloaded = doc.pdf_downloaded;
                        parsed.pdf_filename = doc.pdf_filename.clone();
                        parsed
                    } else {
                        let mut rep = parser.reparse_text_metadata(&doc);
                        rep.raw_html = Some(html);
                        rep
                    }
                } else {
                    parser.reparse_text_metadata(&doc)
                }
            } else {
                parser.reparse_text_metadata(&doc)
            };

            if used_raw_html {
                report.reparsed_from_html += 1;
            } else {
                report.reparsed_from_text += 1;
            }

            if updated.judgment_date.is_none() {
                updated.judgment_date = doc.judgment_date.clone();
            }
            if updated.judgment_date_iso.is_none() {
                updated.judgment_date_iso = doc.judgment_date_iso.clone();
            }

            self.save_document(&updated, None, None, None)?;
        }

        if reindex_rag {
            report.rag_chunks_indexed =
                crate::rag::HybridRagEngine::default().index_all(self, 1200, true)?;
        }

        Ok(report)
    }

    /// Delete the corpus files and recreate a fresh SQLite database for dev resets.
    pub fn reset_storage(&self) -> Result<ResetResult> {
        let mut removed_db = false;
        let mut removed_output = false;

        {
            let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            // Swap with in-memory connection before unlinking WAL/DB files
            let tmp = Connection::open_in_memory()?;
            *guard = tmp;
        }

        if self.db_path.exists() {
            let _ = fs::remove_file(&self.db_path);
            for suffix in ["-wal", "-shm"] {
                let aux = PathBuf::from(format!("{}{}", self.db_path.display(), suffix));
                let _ = fs::remove_file(aux);
            }
            removed_db = true;
        }

        if self.output_dir.exists() {
            for entry in fs::read_dir(&self.output_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.file_name().and_then(|n| n.to_str()) == Some(".gitignore") {
                    continue;
                }
                if path.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
            removed_output = true;
        }

        fs::create_dir_all(&self.output_dir)?;
        let fresh = Self::configure_connection(&self.db_path)?;
        {
            let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            *guard = fresh;
        }
        self.init_db()?;

        Ok(ResetResult {
            output_dir: self.output_dir.display().to_string(),
            db_path: self.db_path.display().to_string(),
            removed_output,
            removed_db,
        })
    }
}
