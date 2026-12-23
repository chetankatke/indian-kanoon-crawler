//! `clap`-based CLI preserving all 17 core commands with `--json` output support.

use crate::ai_research::LegalResearchEngine;
use crate::browser::BrowserManager;
use crate::config::{BrowserConfig, CrawlerConfig, StorageConfig};
use crate::crawler::IndianKanoonCrawler;
use crate::hierarchy::HierarchyExplorer;
use crate::proxy_utils::{fetch_and_validate_proxies, fetch_proxy_list, DEFAULT_PROXY_LIST_URL};
use crate::storage::StorageManager;
use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use comfy_table::{presets::UTF8_FULL, Cell, Table};
use serde::Serialize;
use std::path::PathBuf;

/// High-performance web crawler and offline Legal AI Research Platform for Indian Kanoon.
#[derive(Debug, Parser)]
#[command(
    name = "ik-crawler",
    version,
    about = "Indian Kanoon crawler & offline Legal AI Research Platform in Rust (Educational & Academic Research Use Only)"
)]
pub struct Cli {
    /// Enable verbose debug logging
    #[arg(short, long, global = true)]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ExportFormat {
    Jsonl,
    Csv,
    Parquet,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum EmbeddingsExportFormat {
    Jsonl,
    Parquet,
}

#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant)]
pub enum Commands {
    /// Explore courts and years taxonomy from /browse/
    Browse {
        /// Court ID (e.g. 'supremecourt', 'delhi') to list available years
        #[arg(short, long)]
        court: Option<String>,
        /// Run browser in headed mode
        #[arg(long)]
        headed: bool,
        /// Custom Chromium/CloakBrowser binary path
        #[arg(long)]
        browser_binary: Option<PathBuf>,
    },

    /// Crawl Indian Kanoon by court, year, month, or search query
    Crawl {
        /// Court ID to crawl (repeatable)
        #[arg(short, long)]
        court: Vec<String>,
        /// Single year to crawl
        #[arg(short, long)]
        year: Option<i32>,
        /// Start year filter
        #[arg(long)]
        start_year: Option<i32>,
        /// End year filter
        #[arg(long)]
        end_year: Option<i32>,
        /// Start judgment date filter (YYYY-MM-DD)
        #[arg(long)]
        date_from: Option<String>,
        /// End judgment date filter (YYYY-MM-DD)
        #[arg(long)]
        date_to: Option<String>,
        /// Month number 1-12 (repeatable)
        #[arg(short, long)]
        month: Vec<u32>,
        /// Search query (e.g. 'doctypes:supremecourt section 302')
        #[arg(short, long)]
        query: Option<String>,
        /// Max total documents to crawl
        #[arg(short = 'n', long)]
        limit: Option<usize>,
        /// Max pages per search query
        #[arg(long)]
        max_pages: Option<usize>,
        /// Number of concurrent worker threads
        #[arg(long, default_value_t = 1)]
        workers: usize,
        /// Output directory for data, PDFs, and SQLite DB
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        /// Disable PDF downloads
        #[arg(long)]
        no_pdf: bool,
        /// Save clean standalone HTML files
        #[arg(long)]
        save_html: bool,
        /// Save only HTML (skip PDF, text, markdown, JSON)
        #[arg(long)]
        html_only: bool,
        /// Organize saved documents by judgment date (YYYY/MM/DD)
        #[arg(long)]
        date_wise: bool,
        /// Organize saved documents by judgment month (YYYY/MM)
        #[arg(long)]
        month_wise: bool,
        /// Store each document inside its own <doc_id>/ subdirectory
        #[arg(long)]
        per_doc_subdir: bool,
        /// Run browser in headed mode
        #[arg(long)]
        headed: bool,
        /// Custom Chromium/CloakBrowser binary path
        #[arg(long)]
        browser_binary: Option<PathBuf>,
        /// HTTP or SOCKS5 proxy URL
        #[arg(long)]
        proxy: Option<String>,
        /// Raw proxy list URL
        #[arg(long)]
        proxy_source_url: Option<String>,
        /// Validate proxies fetched from source URL
        #[arg(long)]
        proxy_validate: bool,
        /// Number of validated proxies to keep from source list
        #[arg(long, default_value_t = 5)]
        proxy_pool_size: usize,
        /// Auto-detect locale and timezone from proxy
        #[arg(long)]
        geoip: bool,
        /// Behavioral preset ('default' or 'careful')
        #[arg(long, default_value = "default")]
        human_preset: String,
        /// IANA timezone (e.g. 'Asia/Kolkata')
        #[arg(long)]
        timezone: Option<String>,
        /// BCP 47 locale (e.g. 'en-IN')
        #[arg(long)]
        locale: Option<String>,
        /// Disable humanize pacing flag
        #[arg(long)]
        no_humanize: bool,
        /// Do not skip previously crawled documents
        #[arg(long)]
        no_resume: bool,
        /// Minimum random delay between requests (seconds)
        #[arg(long, default_value_t = 1.0)]
        delay_min: f64,
        /// Maximum random delay between requests (seconds)
        #[arg(long, default_value_t = 3.0)]
        delay_max: f64,
    },

    /// Scrape a single document by doc ID
    Doc {
        /// Indian Kanoon document ID
        doc_id: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        no_pdf: bool,
        #[arg(long)]
        save_html: bool,
        #[arg(long)]
        per_doc_subdir: bool,
        #[arg(long)]
        headed: bool,
        #[arg(long)]
        browser_binary: Option<PathBuf>,
    },

    /// Generate a comprehensive, lawyer-ready legal case brief
    Brief {
        doc_id: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Classify a document into legal domains and topics
    Topics {
        doc_id: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Search judgments by exact or partial citation string
    CitationLookup {
        citation: String,
        #[arg(short = 'n', long, default_value_t = 10)]
        limit: usize,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Find conceptually similar judgments via smoothed TF-IDF cosine similarity
    Similar {
        doc_id: String,
        #[arg(short = 'n', long, default_value_t = 5)]
        limit: usize,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Display incoming and outgoing citation graph network with Shepard good-law signal
    Graph {
        doc_id: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Compute Shepardizing precedent treatment rollup and good-law status for a judgment
    Shepardize {
        doc_id: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Search downloaded judgments offline using SQLite FTS5
    SearchLocal {
        query: String,
        #[arg(short = 'n', long, default_value_t = 10)]
        limit: usize,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        court: Option<String>,
        #[arg(long)]
        year: Option<i32>,
        #[arg(long)]
        date_from: Option<String>,
        #[arg(long)]
        date_to: Option<String>,
        /// Disable automatic IPC/CrPC/IEA <-> BNS/BNSS/BSA query expansion
        #[arg(long)]
        no_expand_statutes: bool,
        #[arg(long)]
        json: bool,
    },

    /// Map IPC/CrPC/IEA sections to BNS/BNSS/BSA equivalents (and vice versa)
    MapStatute {
        /// Free-text query (e.g. 'Section 302 IPC', 'BNSS 528', '65B IEA')
        query: Option<String>,
        /// Explicit statute code (ipc, bns, crpc, bnss, iea, bsa)
        #[arg(long)]
        code: Option<String>,
        /// Explicit section number (used with --code)
        #[arg(long)]
        section: Option<String>,
        /// List the full statutory correspondence table
        #[arg(long)]
        list: bool,
        #[arg(long)]
        json: bool,
    },

    /// Show SQLite database and crawl statistics
    Stats {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Export scraped database records to JSONL, CSV, or Snappy Parquet
    Export {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(short = 'f', long, default_value = "./data/export.jsonl")]
        output_file: PathBuf,
        #[arg(long, value_enum, default_value_t = ExportFormat::Jsonl)]
        format: ExportFormat,
    },

    /// Export chunked corpus for vector embeddings (JSONL or Snappy Parquet)
    ExportEmbeddings {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(short = 'f', long, default_value = "./data/embeddings_corpus.jsonl")]
        output_file: PathBuf,
        #[arg(long, default_value_t = 1200)]
        chunk_size: usize,
        #[arg(long, value_enum, default_value_t = EmbeddingsExportFormat::Jsonl)]
        format: EmbeddingsExportFormat,
    },

    /// Retry failed crawl_queue items and/or failed browse manifests with exponential backoff
    RetryFailed {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        /// Target scope: all, docs, or manifests
        #[arg(long, default_value = "all")]
        target: String,
        #[arg(long, default_value_t = 3)]
        max_retries: i64,
        #[arg(long, default_value_t = 1.5)]
        backoff_base: f64,
        #[arg(short = 'n', long, default_value_t = 50)]
        limit: usize,
        /// Reset eligible failed items to 'pending' offline without launching Chrome
        #[arg(long)]
        reset_only: bool,
        /// Report eligible failed items without modifying state or launching Chrome
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },

    /// Show cases linked from a document via citation graph
    RelatedCases {
        doc_id: String,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Run an integrity audit over stored artifacts
    Audit {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Delete crawl output and database for a clean development test run
    DevReset {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
    },

    /// Fetch proxies from a public proxy list and optionally validate them
    ProxyFetch {
        #[arg(long, default_value = DEFAULT_PROXY_LIST_URL)]
        proxy_source_url: String,
        #[arg(short = 'n', long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        validate: bool,
        #[arg(long)]
        no_shuffle: bool,
    },

    /// Build or refresh hybrid RAG chunks and vector embeddings in SQLite
    IndexRag {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long, default_value_t = 1200)]
        chunk_size: usize,
        #[arg(long)]
        force: bool,
        /// Optional OpenAI-compatible or Ollama embedding endpoint URL
        #[arg(long)]
        embedding_url: Option<String>,
        /// Model name used with --embedding-url
        #[arg(long, default_value = "nomic-embed-text")]
        embedding_model: String,
        #[arg(long)]
        json: bool,
    },

    /// Hybrid dense vector + BM25 search with Reciprocal Rank Fusion (RRF)
    RagSearch {
        query: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(short = 'n', long, default_value_t = 10)]
        limit: usize,
        /// Retrieval mode: hybrid, bm25, or dense
        #[arg(long, default_value = "hybrid")]
        mode: String,
        #[arg(long)]
        court: Option<String>,
        #[arg(long)]
        year: Option<i32>,
        #[arg(long)]
        no_expand_statutes: bool,
        #[arg(long)]
        json: bool,
    },

    /// Launch the interactive Axum Legal AI Explorer web UI and REST API
    Serve {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },

    /// Generate a paragraph-grounded LLM case synthesis (Ollama, OpenAI, or Gemini)
    Synthesize {
        doc_id: String,
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        /// Provider: ollama, openai, or gemini
        #[arg(long, default_value = "ollama")]
        provider: String,
        /// Override default provider model name
        #[arg(long)]
        model: Option<String>,
        /// Optional API base URL override
        #[arg(long)]
        api_base: Option<String>,
        #[arg(long)]
        json: bool,
    },

    /// Offline re-parsing and re-indexing over saved HTML or text artifacts
    Reparse {
        #[arg(short, long, default_value = "./data")]
        output_dir: PathBuf,
        /// Optional single document ID to reparse
        #[arg(long)]
        doc_id: Option<String>,
        /// Rebuild RAG chunks and dense embeddings after reparsing
        #[arg(long)]
        reindex_rag: bool,
        #[arg(long)]
        json: bool,
    },

    /// Show browser engine diagnostic status and discovered Chromium/CloakBrowser binary info
    CloakInfo {
        #[arg(long)]
        browser_binary: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

fn open_storage(output_dir: PathBuf) -> Result<StorageManager> {
    StorageManager::open(StorageConfig {
        output_dir,
        ..Default::default()
    })
}

fn print_json<T: Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn new_table(headers: &[&str]) -> Table {
    let mut table = Table::new();
    table.load_preset(UTF8_FULL);
    table.set_header(headers.iter().map(|h| Cell::new(*h)));
    table
}

/// Dispatch parsed CLI commands.
pub fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Browse {
            court,
            headed,
            browser_binary,
        } => {
            let mut browser = BrowserManager::new(BrowserConfig {
                headless: !headed,
                browser_binary,
                ..Default::default()
            });
            let hierarchy = HierarchyExplorer::default();
            if let Some(court_id) = court {
                let years = hierarchy.get_court_years(&mut browser, &court_id)?;
                if years.is_empty() {
                    println!("No years found for court '{}'", court_id);
                    return Ok(());
                }
                let mut table = new_table(&["Year", "Documents Count", "URL"]);
                let mut total = 0usize;
                for y in &years {
                    total += y.doc_count;
                    table.add_row(vec![y.year.to_string(), y.doc_count.to_string(), y.url.clone()]);
                }
                println!("{table}");
                println!("Total indexed judgments across {} years: {}", years.len(), total);
            } else {
                let courts = hierarchy.get_all_courts(&mut browser)?;
                if courts.is_empty() {
                    println!("Failed to retrieve courts list.");
                    return Ok(());
                }
                let mut table = new_table(&["Category", "Court ID", "Court Name", "URL"]);
                for c in &courts {
                    table.add_row(vec![
                        c.category.clone(),
                        c.court_id.clone(),
                        c.name.clone(),
                        c.url.clone(),
                    ]);
                }
                println!("{table}");
                println!("Discovered {} courts and tribunals.", courts.len());
            }
        }

        Commands::Crawl {
            court,
            year,
            start_year,
            end_year,
            date_from,
            date_to,
            month,
            query,
            limit,
            max_pages,
            workers,
            output_dir,
            no_pdf,
            save_html,
            html_only,
            date_wise,
            month_wise,
            per_doc_subdir,
            headed,
            browser_binary,
            proxy,
            proxy_source_url,
            proxy_validate,
            proxy_pool_size,
            geoip,
            human_preset,
            timezone,
            locale,
            no_humanize,
            no_resume,
            delay_min,
            delay_max,
        } => {
            let (sy, ey) = if let Some(y) = year {
                (Some(y), Some(y))
            } else {
                (start_year, end_year)
            };
            let cfg = CrawlerConfig {
                courts: court,
                start_year: sy,
                end_year: ey,
                date_from,
                date_to,
                months: month,
                query: query.clone(),
                max_docs: limit,
                max_pages_per_query: max_pages,
                workers,
                delay_min,
                delay_max,
                resume: !no_resume,
                browser: BrowserConfig {
                    headless: !headed,
                    humanize: !no_humanize,
                    human_preset,
                    proxy,
                    proxy_source_url,
                    proxy_validate,
                    proxy_pool_size,
                    proxy_cache_path: Some(output_dir.join("proxy-cache.json")),
                    geoip,
                    timezone,
                    locale,
                    browser_binary,
                    ..Default::default()
                },
                storage: StorageConfig {
                    output_dir,
                    save_pdf: !no_pdf && !html_only,
                    save_raw_html: save_html || html_only,
                    save_text: !html_only,
                    save_markdown: !html_only,
                    save_json: !html_only,
                    organize_by_judgment_date: date_wise,
                    organize_by_judgment_month: month_wise,
                    per_doc_subdir,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut crawler = IndianKanoonCrawler::new(cfg)?;
            let count = if let Some(q) = query {
                crawler.crawl_search_query(&q, None, None, None, 0)?
            } else {
                crawler.crawl_browse()?
            };
            let stats = crawler.storage.get_stats()?;
            println!("Crawl completed. Total documents scraped: {}", count);
            println!(
                "Total in Database: {} documents ({} PDFs)",
                stats.total_documents, stats.total_pdfs
            );
        }

        Commands::Doc {
            doc_id,
            output_dir,
            no_pdf,
            save_html,
            per_doc_subdir,
            headed,
            browser_binary,
        } => {
            let cfg = CrawlerConfig {
                browser: BrowserConfig {
                    headless: !headed,
                    browser_binary,
                    ..Default::default()
                },
                storage: StorageConfig {
                    output_dir,
                    save_pdf: !no_pdf,
                    save_raw_html: save_html,
                    per_doc_subdir,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut crawler = IndianKanoonCrawler::new(cfg)?;
            match crawler.scrape_document(&doc_id, None, None)? {
                Some(doc) => {
                    let mut table = new_table(&["Field", "Value"]);
                    table.add_row(vec!["Doc ID", &doc.doc_id]);
                    table.add_row(vec!["Title", &doc.title]);
                    table.add_row(vec!["Court", doc.court.as_deref().unwrap_or("N/A")]);
                    table.add_row(vec!["Date", doc.judgment_date.as_deref().unwrap_or("N/A")]);
                    table.add_row(vec!["Bench", doc.bench.as_deref().unwrap_or("N/A")]);
                    table.add_row(vec!["Citations", doc.citations.as_deref().unwrap_or("N/A")]);
                    table.add_row(vec![
                        "PDF",
                        &format!(
                            "{} ({})",
                            doc.pdf_downloaded,
                            doc.pdf_filename.as_deref().unwrap_or("None")
                        ),
                    ]);
                    table.add_row(vec!["Text Length", &doc.clean_text.len().to_string()]);
                    println!("{table}");
                }
                None => println!("Document {} skipped or unavailable.", doc_id),
            }
        }

        Commands::Brief {
            doc_id,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let Some(doc) = storage.get_document_data(&doc_id)? else {
                println!("Document '{}' not found in local storage.", doc_id);
                return Ok(());
            };
            let shepard = storage.get_shepard_report(&doc_id).ok();
            let mut brief = LegalResearchEngine::new()
                .generate_case_brief_with_shepard(&doc, shepard.as_ref());
            brief.grounded_synthesis = storage.get_synthesis(&doc_id).ok().flatten();
            if json {
                print_json(&brief)?;
                return Ok(());
            }
            let mut table = new_table(&["Field", "Value"]);
            table.add_row(vec!["Doc ID", &brief.doc_id]);
            table.add_row(vec!["Title", &brief.title]);
            if let Some(ref sig) = brief.good_law_signal {
                table.add_row(vec!["Good-Law Signal", sig]);
            }
            if let Some(ref warn) = brief.shepard_warning {
                table.add_row(vec!["Shepard Warning", warn]);
            }
            table.add_row(vec!["Court", brief.court.as_deref().unwrap_or("N/A")]);
            table.add_row(vec!["Bench", brief.bench.as_deref().unwrap_or("N/A")]);
            table.add_row(vec!["Date", brief.judgment_date.as_deref().unwrap_or("N/A")]);
            table.add_row(vec!["Disposition", &brief.disposition]);
            table.add_row(vec!["Topics", &brief.primary_topics.join(", ")]);
            if !brief.statutory_equivalents.is_empty() {
                table.add_row(vec![
                    "Statutory Equivalents",
                    &brief.statutory_equivalents.join("\n"),
                ]);
            }
            table.add_row(vec!["Summary", &brief.executive_summary]);
            if let Some(ref ratio) = brief.ratio_decidendi {
                table.add_row(vec!["Ratio", ratio]);
            }
            if let Some(ref op) = brief.operative_order {
                table.add_row(vec!["Operative Order", op]);
            }
            if let Some(ref syn) = brief.grounded_synthesis {
                table.add_row(vec![
                    "LLM Headnote",
                    &format!("({}/{}) {}", syn.provider, syn.model, syn.headnote),
                ]);
            }
            println!("{table}");
        }

        Commands::Topics {
            doc_id,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let Some(doc) = storage.get_document_data(&doc_id)? else {
                println!("Document '{}' not found in local storage.", doc_id);
                return Ok(());
            };
            let topics = LegalResearchEngine::new().classify_topics(&doc);
            if json {
                print_json(&topics)?;
                return Ok(());
            }
            if topics.is_empty() {
                println!("No specialized legal domain identified.");
                return Ok(());
            }
            let mut table = new_table(&["Legal Domain", "Confidence", "Keywords", "Acts"]);
            for t in &topics {
                table.add_row(vec![
                    t.topic.clone(),
                    format!("{}%", (t.confidence * 100.0).round() as i64),
                    t.matched_keywords.join(", "),
                    t.matched_acts.join(", "),
                ]);
            }
            println!("{table}");
        }

        Commands::CitationLookup {
            citation,
            limit,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let rows = storage.lookup_by_citation(&citation, limit)?;
            if json {
                print_json(&rows)?;
                return Ok(());
            }
            if rows.is_empty() {
                println!("No documents matched citation: '{}'", citation);
                return Ok(());
            }
            let mut table = new_table(&["Doc ID", "Court", "Date", "Citations", "Title"]);
            for r in &rows {
                table.add_row(vec![
                    r.doc_id.clone(),
                    r.court.clone().unwrap_or_else(|| "N/A".to_string()),
                    r.judgment_date.clone().unwrap_or_else(|| "N/A".to_string()),
                    r.citations.clone().unwrap_or_else(|| "N/A".to_string()),
                    r.title.clone(),
                ]);
            }
            println!("{table}");
        }

        Commands::Similar {
            doc_id,
            limit,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let Some(target) = storage.get_document_data(&doc_id)? else {
                println!("Document '{}' not found in local storage.", doc_id);
                return Ok(());
            };
            let candidates = storage.get_all_documents(Some(500))?;
            let matches = LegalResearchEngine::new().compute_document_similarity(&target, &candidates, limit);
            if json {
                print_json(&matches)?;
                return Ok(());
            }
            if matches.is_empty() {
                println!("No similar judgments found in database.");
                return Ok(());
            }
            let mut table = new_table(&["Doc ID", "Score", "Court", "Shared Terms", "Title"]);
            for m in &matches {
                table.add_row(vec![
                    m.doc_id.clone(),
                    format!("{:.3}", m.score),
                    m.court.clone().unwrap_or_else(|| "N/A".to_string()),
                    m.shared_terms.join(", "),
                    m.title.clone(),
                ]);
            }
            println!("{table}");
        }

        Commands::Graph {
            doc_id,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let graph = storage.get_citation_graph(&doc_id)?;
            let shepard = storage.get_shepard_report(&doc_id).ok();
            if json {
                print_json(&serde_json::json!({
                    "graph": graph,
                    "shepard": shepard,
                }))?;
                return Ok(());
            }
            if let Some(ref rep) = shepard {
                println!(
                    "Shepard Status: {} — {}",
                    rep.signal.badge(),
                    rep.status_summary
                );
                if let Some(ref w) = rep.authoritative_warning {
                    println!("  {}", w);
                }
            }
            println!(
                "Citation Graph for #{} — Outgoing: {}, Incoming: {}",
                doc_id, graph.total_cites, graph.total_cited_by
            );
            if !graph.cites.is_empty() {
                let mut t = new_table(&["Outgoing Doc ID", "Court", "Treatment", "Title"]);
                for c in graph.cites.iter().take(15) {
                    t.add_row(vec![
                        c.doc_id.clone(),
                        c.court.clone().unwrap_or_else(|| "N/A".to_string()),
                        c.treatment.clone().unwrap_or_else(|| "cited".to_string()),
                        c.title.clone(),
                    ]);
                }
                println!("{t}");
            }
            if !graph.cited_by.is_empty() {
                let mut t = new_table(&["Incoming Doc ID", "Court", "Treatment", "Title"]);
                for c in graph.cited_by.iter().take(15) {
                    t.add_row(vec![
                        c.doc_id.clone(),
                        c.court.clone().unwrap_or_else(|| "N/A".to_string()),
                        c.treatment.clone().unwrap_or_else(|| "cited".to_string()),
                        c.title.clone(),
                    ]);
                }
                println!("{t}");
            }
        }

        Commands::Shepardize {
            doc_id,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let report = storage.get_shepard_report(&doc_id)?;
            if json {
                print_json(&report)?;
                return Ok(());
            }
            let mut summary = new_table(&["Field", "Value"]);
            summary.add_row(vec!["Doc ID", &report.doc_id]);
            summary.add_row(vec!["Title", &report.title]);
            summary.add_row(vec!["Court", report.court.as_deref().unwrap_or("N/A")]);
            summary.add_row(vec![
                "Bench (Est. Size)",
                &format!(
                    "{} ({})",
                    report.bench.as_deref().unwrap_or("N/A"),
                    report.estimated_bench_size
                ),
            ]);
            summary.add_row(vec!["Good-Law Signal", report.signal.badge()]);
            summary.add_row(vec!["Status", &report.status_summary]);
            if let Some(ref w) = report.authoritative_warning {
                summary.add_row(vec!["Warning", w]);
            }
            println!("{summary}");

            if !report.negative_authorities.is_empty() {
                let mut nt = new_table(&["Doc ID", "Treatment", "Court", "Bench Size", "Title"]);
                for a in &report.negative_authorities {
                    nt.add_row(vec![
                        a.source_doc_id.clone(),
                        a.treatment.clone(),
                        a.court.clone().unwrap_or_else(|| "N/A".to_string()),
                        a.estimated_bench_size.to_string(),
                        a.title.clone(),
                    ]);
                }
                println!("Negative / Distinguishing Authorities:\n{nt}");
            }
            if !report.positive_authorities.is_empty() {
                let mut pt = new_table(&["Doc ID", "Treatment", "Court", "Bench Size", "Title"]);
                for a in &report.positive_authorities {
                    pt.add_row(vec![
                        a.source_doc_id.clone(),
                        a.treatment.clone(),
                        a.court.clone().unwrap_or_else(|| "N/A".to_string()),
                        a.estimated_bench_size.to_string(),
                        a.title.clone(),
                    ]);
                }
                println!("Positive / Neutral Authorities:\n{pt}");
            }
        }

        Commands::SearchLocal {
            query,
            limit,
            output_dir,
            court,
            year,
            date_from,
            date_to,
            no_expand_statutes,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let expanded = crate::statute_mapper::expand_search_query(&query);
            let hits = storage.search_local_docs(
                &query,
                limit,
                court.as_deref(),
                year,
                date_from.as_deref(),
                date_to.as_deref(),
                !no_expand_statutes,
            )?;
            if json {
                print_json(&serde_json::json!({
                    "query": query,
                    "expanded_fts_query": if no_expand_statutes { query.clone() } else { expanded.fts_query },
                    "applied_mappings": if no_expand_statutes { vec![] } else { expanded.applied_mappings },
                    "hits": hits,
                }))?;
                return Ok(());
            }
            if !no_expand_statutes && !expanded.applied_mappings.is_empty() {
                let labels: Vec<String> = expanded
                    .applied_mappings
                    .iter()
                    .map(|m| {
                        format!(
                            "{} {} <-> {} {}",
                            m.query_code, m.query_section, m.equivalent_code, m.equivalent_section
                        )
                    })
                    .collect();
                println!("Expanded statutes: {}", labels.join(" | "));
            }
            if hits.is_empty() {
                println!("No local matches found for query: '{}'", query);
                return Ok(());
            }
            let mut table = new_table(&["Doc ID", "Court", "Date", "Title", "Snippet"]);
            for h in &hits {
                table.add_row(vec![
                    h.doc_id.clone(),
                    h.court.clone().unwrap_or_else(|| "N/A".to_string()),
                    h.judgment_date.clone().unwrap_or_else(|| "N/A".to_string()),
                    h.title.clone(),
                    h.matched_snippet.clone(),
                ]);
            }
            println!("{table}");
        }

        Commands::MapStatute {
            query,
            code,
            section,
            list,
            json,
        } => {
            if list {
                let all = crate::statute_mapper::all_mappings();
                if json {
                    print_json(&all)?;
                    return Ok(());
                }
                let mut table = new_table(&["Old", "New", "Title", "Notes"]);
                for m in all {
                    table.add_row(vec![
                        format!("{} {}", m.old_code, m.old_section),
                        format!("{} {}", m.new_code, m.new_section),
                        m.title.to_string(),
                        m.notes.to_string(),
                    ]);
                }
                println!("{table}");
                println!("Total mapped provisions: {}", all.len());
                return Ok(());
            }

            let matches = if let (Some(c_raw), Some(sec)) = (code, section) {
                let parsed_code = crate::statute_mapper::StatuteCode::parse_alias(&c_raw)
                    .ok_or_else(|| anyhow::anyhow!("Unknown statute code '{}'", c_raw))?;
                crate::statute_mapper::lookup(parsed_code, &sec)
                    .into_iter()
                    .map(|m| {
                        let (eq_c, eq_s, q_s) = if m.old_code == parsed_code {
                            (m.new_code, m.new_section, m.old_section)
                        } else {
                            (m.old_code, m.old_section, m.new_section)
                        };
                        crate::statute_mapper::MatchedStatute {
                            query_code: parsed_code,
                            query_section: q_s.to_string(),
                            equivalent_code: eq_c,
                            equivalent_section: eq_s.to_string(),
                            title: m.title.to_string(),
                            notes: m.notes.to_string(),
                            canonical_id: m.canonical_id(),
                        }
                    })
                    .collect::<Vec<_>>()
            } else if let Some(q) = query {
                crate::statute_mapper::parse_and_lookup(&q)
            } else {
                anyhow::bail!("Provide a query, --code and --section, or --list");
            };

            if json {
                print_json(&matches)?;
                return Ok(());
            }
            if matches.is_empty() {
                println!("No statutory mapping found.");
                return Ok(());
            }
            let mut table = new_table(&["Input", "Equivalent", "Title", "Notes"]);
            for m in &matches {
                table.add_row(vec![
                    format!("{} {}", m.query_code, m.query_section),
                    format!("{} {}", m.equivalent_code, m.equivalent_section),
                    m.title.clone(),
                    m.notes.clone(),
                ]);
            }
            println!("{table}");
        }

        Commands::Stats { output_dir, json } => {
            let storage = open_storage(output_dir)?;
            let stats = storage.get_stats()?;
            if json {
                print_json(&stats)?;
                return Ok(());
            }
            let mut table = new_table(&["Metric", "Value"]);
            table.add_row(vec!["Total Scraped Documents", &stats.total_documents.to_string()]);
            table.add_row(vec!["Total Downloaded PDFs", &stats.total_pdfs.to_string()]);
            table.add_row(vec!["Database Location", &stats.db_path]);
            table.add_row(vec!["Queue Completed", &stats.queue.get("completed").copied().unwrap_or(0).to_string()]);
            table.add_row(vec!["Queue Failed", &stats.queue.get("failed").copied().unwrap_or(0).to_string()]);
            table.add_row(vec!["Queue Pending", &stats.queue.get("pending").copied().unwrap_or(0).to_string()]);
            table.add_row(vec!["Manifests Completed", &stats.manifests.get("completed").copied().unwrap_or(0).to_string()]);
            table.add_row(vec!["Manifests Failed", &stats.manifests.get("failed").copied().unwrap_or(0).to_string()]);
            table.add_row(vec!["Manifests Pending", &stats.manifests.get("pending").copied().unwrap_or(0).to_string()]);
            println!("{table}");
            if !stats.top_courts.is_empty() {
                let mut ct = new_table(&["Court", "Documents"]);
                for (court, cnt) in &stats.top_courts {
                    ct.add_row(vec![court.clone(), cnt.to_string()]);
                }
                println!("{ct}");
            }
        }

        Commands::Export {
            output_dir,
            output_file,
            format,
        } => {
            let storage = open_storage(output_dir)?;
            let count = match format {
                ExportFormat::Jsonl => storage.export_jsonl(&output_file)?,
                ExportFormat::Csv => storage.export_csv(&output_file)?,
                ExportFormat::Parquet => {
                    crate::parquet_export::export_documents_parquet(&storage, &output_file)?
                }
            };
            println!(
                "Successfully exported {} documents to {}",
                count,
                output_file.display()
            );
        }

        Commands::ExportEmbeddings {
            output_dir,
            output_file,
            chunk_size,
            format,
        } => {
            let storage = open_storage(output_dir)?;
            let count = match format {
                EmbeddingsExportFormat::Jsonl => {
                    storage.export_embeddings_corpus(&output_file, chunk_size)?
                }
                EmbeddingsExportFormat::Parquet => {
                    crate::parquet_export::export_embeddings_parquet(
                        &storage,
                        &output_file,
                        chunk_size,
                    )?
                }
            };
            println!(
                "Successfully exported {} embedding-ready chunks to {}",
                count,
                output_file.display()
            );
        }

        Commands::RetryFailed {
            output_dir,
            target,
            max_retries,
            backoff_base,
            limit,
            reset_only,
            dry_run,
            json,
        } => {
            let retry_target = crate::crawler::RetryTarget::parse(&target)?;
            let mut crawler = IndianKanoonCrawler::new(CrawlerConfig {
                storage: StorageConfig {
                    output_dir,
                    ..Default::default()
                },
                ..Default::default()
            })?;
            let report = crawler.retry_failed(&crate::crawler::RetryOptions {
                target: retry_target,
                max_retries,
                backoff_base_secs: backoff_base,
                limit,
                reset_only,
                dry_run,
            })?;
            if json {
                print_json(&report)?;
                return Ok(());
            }
            let mut table = new_table(&["Metric", "Value"]);
            table.add_row(vec!["Eligible Docs", &report.eligible_docs.to_string()]);
            table.add_row(vec![
                "Eligible Manifests",
                &report.eligible_manifests.to_string(),
            ]);
            table.add_row(vec!["Reset Docs", &report.reset_docs.to_string()]);
            table.add_row(vec![
                "Reset Manifests",
                &report.reset_manifests.to_string(),
            ]);
            table.add_row(vec!["Retried Docs", &report.retried_docs.to_string()]);
            table.add_row(vec!["Succeeded Docs", &report.succeeded_docs.to_string()]);
            table.add_row(vec![
                "Retried Manifests",
                &report.retried_manifests.to_string(),
            ]);
            table.add_row(vec![
                "Succeeded Manifests",
                &report.succeeded_manifests.to_string(),
            ]);
            println!("{table}");
        }

        Commands::RelatedCases {
            doc_id,
            limit,
            output_dir,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let results = storage.get_related_cases(&doc_id, limit)?;
            if json {
                print_json(&results)?;
                return Ok(());
            }
            if results.is_empty() {
                println!("No related cases found for doc: {}", doc_id);
                return Ok(());
            }
            let mut table = new_table(&["Doc ID", "Court", "Date", "Title"]);
            for r in &results {
                table.add_row(vec![
                    r.get("doc_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    r.get("court").and_then(|v| v.as_str()).unwrap_or("N/A").to_string(),
                    r.get("judgment_date").and_then(|v| v.as_str()).unwrap_or("N/A").to_string(),
                    r.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                ]);
            }
            println!("{table}");
        }

        Commands::Audit { output_dir, json } => {
            let storage = open_storage(output_dir)?;
            let report = storage.audit_integrity()?;
            if json {
                print_json(&report)?;
                return Ok(());
            }
            let mut table = new_table(&["Metric", "Value"]);
            table.add_row(vec!["Documents", &report.documents.to_string()]);
            table.add_row(vec!["Missing Files", &report.missing_files.to_string()]);
            table.add_row(vec!["Missing PDFs", &report.missing_pdfs.to_string()]);
            println!("{table}");
        }

        Commands::DevReset { output_dir } => {
            let storage = open_storage(output_dir)?;
            let res = storage.reset_storage()?;
            let mut table = new_table(&["Item", "Status"]);
            table.add_row(vec!["Output Directory", if res.removed_output { "Removed" } else { "Kept" }]);
            table.add_row(vec!["Database", if res.removed_db { "Removed" } else { "Kept" }]);
            table.add_row(vec!["Path", &res.output_dir]);
            println!("{table}");
        }

        Commands::ProxyFetch {
            proxy_source_url,
            limit,
            validate,
            no_shuffle,
        } => {
            let proxies = if validate {
                fetch_and_validate_proxies(
                    &proxy_source_url,
                    Some(limit),
                    !no_shuffle,
                    4.0,
                    8,
                    false,
                )?
            } else {
                let mut list = fetch_proxy_list(&proxy_source_url, 20.0)?;
                list.truncate(limit);
                list
            };
            if proxies.is_empty() {
                println!("No proxies returned.");
                return Ok(());
            }
            let mut table = new_table(&["Proxy"]);
            for p in &proxies {
                table.add_row(vec![p]);
            }
            println!("{table}");
        }

        Commands::IndexRag {
            output_dir,
            chunk_size,
            force,
            embedding_url,
            embedding_model,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let engine = if let Some(url) = embedding_url {
                let api_key = std::env::var("OPENAI_API_KEY").ok();
                crate::rag::HybridRagEngine::with_embedder(Box::new(
                    crate::rag::HttpEmbedder::new(url, embedding_model, api_key)?,
                ))
            } else {
                crate::rag::HybridRagEngine::default()
            };
            let indexed = engine.index_all(&storage, chunk_size, force)?;
            if json {
                print_json(&serde_json::json!({ "indexed_chunks": indexed, "force": force }))?;
            } else {
                println!("Indexed {} chunk(s) into SQLite RAG store.", indexed);
            }
        }

        Commands::RagSearch {
            query,
            output_dir,
            limit,
            mode,
            court,
            year,
            no_expand_statutes,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let engine = crate::rag::HybridRagEngine::default();
            let opts = crate::rag::RagQueryOptions {
                limit,
                court,
                year,
                expand_statutes: !no_expand_statutes,
                rrf_k: 60.0,
            };
            let hits = engine.search(
                &storage,
                &query,
                crate::rag::RagSearchMode::parse(&mode),
                &opts,
            )?;
            if json {
                print_json(&hits)?;
                return Ok(());
            }
            if hits.is_empty() {
                println!("No RAG hits found for '{}'", query);
                return Ok(());
            }
            let mut table = new_table(&["Doc ID", "RRF", "Signal", "Court", "Section", "Snippet"]);
            for h in &hits {
                table.add_row(vec![
                    h.doc_id.clone(),
                    format!("{:.4}", h.rrf_score),
                    h.good_law_signal.badge().to_string(),
                    h.court.clone().unwrap_or_else(|| "N/A".to_string()),
                    h.section_name.clone(),
                    h.text_snippet.clone(),
                ]);
            }
            println!("{table}");
        }

        Commands::Serve {
            output_dir,
            host,
            port,
        } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(crate::server::serve(output_dir, &host, port))?;
        }

        Commands::Synthesize {
            doc_id,
            output_dir,
            provider,
            model,
            api_base,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let Some(doc) = storage.get_document_data(&doc_id)? else {
                println!("Document '{}' not found in local storage.", doc_id);
                return Ok(());
            };
            let prov = crate::llm::LlmProvider::parse(&provider)?;
            let cfg = crate::llm::LlmClientConfig::for_provider(prov, model, api_base, None);
            let synth = crate::llm::LlmSynthesizer::new(cfg)?;
            let rt = tokio::runtime::Runtime::new()?;
            let result = rt.block_on(synth.synthesize(&doc))?;
            storage.save_synthesis(&result)?;
            if json {
                print_json(&result)?;
                return Ok(());
            }
            let mut table = new_table(&["Field", "Value"]);
            table.add_row(vec!["Doc ID", &result.doc_id]);
            table.add_row(vec!["Provider / Model", &format!("{}/{}", result.provider, result.model)]);
            table.add_row(vec!["Headnote", &result.headnote]);
            table.add_row(vec!["Material Facts", &result.material_facts]);
            table.add_row(vec!["Ratio Decidendi", &result.ratio_decidendi]);
            table.add_row(vec!["Disposition", &result.disposition]);
            table.add_row(vec![
                "Paragraph Grounding",
                &format!(
                    "{} paragraphs ({} invalid ref(s) stripped)",
                    result.total_paragraphs, result.stripped_invalid_refs
                ),
            ]);
            println!("{table}");
            if !result.holdings.is_empty() {
                let mut ht = new_table(&["Holding", "Verified [Para N] Refs"]);
                for h in &result.holdings {
                    let refs = h
                        .paragraph_refs
                        .iter()
                        .map(|n| format!("Para {}", n))
                        .collect::<Vec<_>>()
                        .join(", ");
                    ht.add_row(vec![h.proposition.clone(), refs]);
                }
                println!("{ht}");
            }
        }

        Commands::Reparse {
            output_dir,
            doc_id,
            reindex_rag,
            json,
        } => {
            let storage = open_storage(output_dir)?;
            let report = storage.reparse_corpus(doc_id.as_deref(), reindex_rag)?;
            if json {
                print_json(&report)?;
                return Ok(());
            }
            let mut table = new_table(&["Metric", "Value"]);
            table.add_row(vec!["Total Checked", &report.total_checked.to_string()]);
            table.add_row(vec!["Reparsed from HTML", &report.reparsed_from_html.to_string()]);
            table.add_row(vec!["Reparsed from Text", &report.reparsed_from_text.to_string()]);
            table.add_row(vec!["RAG Chunks Indexed", &report.rag_chunks_indexed.to_string()]);
            println!("{table}");
        }

        Commands::CloakInfo {
            browser_binary,
            json,
        } => {
            let info = BrowserManager::get_stealth_info(browser_binary.as_deref());
            if json {
                print_json(&info)?;
                return Ok(());
            }
            let mut table = new_table(&["Property", "Value"]);
            for (k, v) in info.as_object().into_iter().flatten() {
                let val_str = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => "N/A".to_string(),
                    other => other.to_string(),
                };
                table.add_row(vec![k.clone(), val_str]);
            }
            println!("{table}");
        }
    }
    Ok(())
}
