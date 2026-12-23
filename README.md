# Indian Kanoon Crawler & Legal AI Research Platform (`v0.2.0` — Rust)

[![Rust 1.85+](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

A high-performance **Rust** web crawler, structured judgment parser, and offline Legal AI research platform for [Indian Kanoon](https://indiankanoon.org/browse/), compiled to a single CLI binary (`ik-crawler`) and reusable library crate (`indian_kanoon`).

> **DISCLAIMER: FOR EDUCATIONAL & RESEARCH PURPOSES ONLY**
>
> This software is provided solely for **academic, educational, and non-commercial legal informatics research**.
> - Users are strictly responsible for complying with Indian Kanoon's terms of service, `robots.txt` directives, and applicable local and international laws.
> - Configure conservative rate limits (`--delay-min` / `--delay-max`) to avoid overloading upstream servers.
> - **Fail-Fast Anti-Bot Policy**: The CDP browser engine (`headless_chrome`) discovers a locally cached CloakBrowser binary (if present) or system Chrome/Chromium and **immediately aborts** with `BrowserError::ChallengeBlocked` whenever a Cloudflare Turnstile, reCAPTCHA, or hCaptcha challenge page is detected. It **never** attempts to solve, click through, wait out, or bypass CAPTCHAs or anti-bot checks.

---

## Table of Contents

- [Key Features](#key-features)
- [Architecture](#architecture)
- [Prerequisites, Build & Installation](#prerequisites-build--installation)
- [Quickstart Workflow](#quickstart-workflow)
- [CLI Reference (`ik-crawler`)](#cli-reference-ik-crawler)
  - [All Subcommands Overview](#all-subcommands-overview)
  - [Crawling, Diagnostics & Proxies](#crawling-diagnostics--proxies)
  - [Offline Legal Research & Statutory Mapping](#offline-legal-research--statutory-mapping)
  - [Hybrid RAG, Web Explorer, LLM Synthesis & Reparse](#hybrid-rag-web-explorer-llm-synthesis--reparse)
  - [Storage Operations & Exports](#storage-operations--exports)
  - [`crawl` Options Reference](#crawl-options-reference)
- [Web Explorer & REST API](#web-explorer--rest-api)
- [Rust Library Usage](#rust-library-usage)
- [Downstream Parquet Analytics](#downstream-parquet-analytics)
- [Output Folder Structure & SQLite Schema](#output-folder-structure--sqlite-schema)
- [Project Layout](#project-layout)
- [Testing & Code Quality](#testing--code-quality)
- [Responsible Crawling Guidelines](#responsible-crawling-guidelines)
- [Legal Disclaimer & License](#legal-disclaimer--license)

---

## Key Features

- **Single-Binary Rust Architecture (`ik-crawler` / `indian_kanoon`)**: Rewritten end-to-end in Rust with `tokio`, `rusqlite` (bundled C SQLite with WAL + FTS5), `scraper`, `headless_chrome` (CDP), `axum`, `arrow`/`parquet`, `reqwest`, and `clap`.
- **Resumable Browse & Search Crawling**: Traverses `/browse/` across courts, years, and months (or `/search/` queries) with SQLite manifest checkpointing, deduplication, judgment date-window filters, worker pool support, and URL-safe query construction.
- **Structured Judgment Parsing & PDF Capture**: Extracts title, court, bench/coram, parties, case number, ISO-normalized dates, statutory acts/sections (including BNS/BNSS/BSA & CPC Orders/Rules), framed issues, disposition, operative orders, precedents with treatment tags, counsel submissions, and citation graph links, alongside clean HTML/Markdown/text/JSON/PDF artifacts.
- **1. IPC / CrPC / IEA ↔ BNS / BNSS / BSA Statutory Cross-Mapper** (`src/statute_mapper.rs`)
  - 160+ bidirectional section mappings covering India's 2023/2024 criminal law overhaul.
  - Supports free-text parsing (`"u/s 482 CrPC, Section 65B IEA"`), explicit `--code`/`--section` lookup, full table dump (`--list`), automatic FTS5 cross-era query expansion in `search-local` and `rag-search` (disable with `--no-expand-statutes`), and `statutory_equivalents` enrichment in `CaseBrief`.
- **2. Shepardizing / Precedent Treatment Rollup** (`src/shepard.rs`)
  - Aggregates incoming citation edges (`overruled`, `doubted`, `distinguished`, `relied upon`, `referred`, `cited`) weighted by court hierarchy rank and estimated bench strength.
  - Emits `GoodLawSignal` badges (`🔴 OVERRULED`, `🟠 DOUBTED`, `🟡 DISTINGUISHED`, `🟢 GOOD LAW`, `⚪ CITED / NEUTRAL`) and authoritative overruling warnings across `shepardize`, `graph`, `brief`, and the Web Explorer.
- **3. Hybrid Dense + BM25 Local RAG & Axum Web Explorer** (`src/rag.rs`, `src/server.rs`)
  - Deterministic offline 384-d `LocalLegalEmbedder` (word unigrams, bigrams, character 3/4-grams, and canonical cross-era statute tokens hashed via SHA-256) with optional remote `HttpEmbedder` (Ollama or OpenAI-compatible embedding endpoints).
  - Fuses SQLite FTS5 BM25 and dense cosine similarity rankings via **Reciprocal Rank Fusion (RRF)** (`k = 60.0`), annotated with Shepard good-law signals.
  - Built-in Axum 0.8 REST API and single-page Legal AI Explorer web UI served locally via `ik-crawler serve`.
- **4. Paragraph-Grounded LLM Synthesis & Offline Re-Parse Pipeline** (`src/llm.rs`, `StorageManager::reparse_corpus`)
  - Optional async LLM synthesizer supporting **Ollama**, **OpenAI** (`OPENAI_API_KEY`), and **Gemini** (`GEMINI_API_KEY`).
  - Deterministically numbers judgment paragraphs (`[Para 1..N]`) and strips hallucinated or out-of-range paragraph references before persisting syntheses in `document_syntheses`.
  - `ik-crawler reparse` re-extracts metadata, refreshes Shepard citation edges, updates FTS5, and optionally rebuilds RAG chunks offline from saved HTML/text files without hitting the network.
- **5. Snappy Apache Parquet Export & Retry Queue** (`src/parquet_export.rs`, `retry-failed`)
  - Exports structured judgments (`export --format parquet`) and chunked `List<Float32>` dense vectors (`export-embeddings --format parquet`) as Snappy-compressed Parquet for HuggingFace `datasets`, DuckDB, and Polars.
  - `retry-failed` inspects (`--dry-run`), resets (`--reset-only`), or re-crawls failed `crawl_queue` items and browse manifests with exponential backoff (`base_secs * 2^min(retries, 10) + jitter`), halting immediately on `BrowserError::ChallengeBlocked`.

---

## Architecture

```text
┌──────────────────────────────────────────────────────────────────────┐
│                         Entrypoints & UI                             │
│  ik-crawler CLI (clap)         │  Axum 0.8 REST API & Web Explorer   │
│  (25 commands, --json output)  │  (GET /, /api/search, /api/docs/*)  │
└───────────────┬────────────────┴──────────────────┬──────────────────┘
                │                                   │
                ▼                                   ▼
┌────────────────────────────────┐  ┌──────────────────────────────────┐
│     Crawling Orchestrator      │  │   Offline Legal AI & Analytics   │
│  - hierarchy.rs (/browse/)     │  │  - statute_mapper.rs (IPC↔BNS)   │
│  - search.rs    (/search/)     │  │  - shepard.rs (GoodLawSignal)    │
│  - crawler.rs   (worker pool,  │  │  - ai_research.rs (brief/TF-IDF) │
│    manifests, retry_failed)    │  │  - rag.rs (384-d + BM25 + RRF)   │
│  - proxy_utils.rs (validation) │  │  - llm.rs (Ollama/OpenAI/Gemini) │
└───────────────┬────────────────┘  │  - parquet_export.rs (Snappy)    │
                │                   └──────────────────┬───────────────┘
                ▼                                      │
┌────────────────────────────────┐                     │
│   Browser & Document Parser    │                     │
│  - browser.rs (headless_chrome │                     │
│    CDP; fail-fast challenge)   │                     │
│  - doc_parser.rs (metadata,    │                     │
│    acts, orders, precedents)   │                     │
└───────────────┬────────────────┘                     │
                │                                      │
                ▼                                      ▼
┌──────────────────────────────────────────────────────────────────────┐
│              Persistence Layer (`<output_dir>/`)                     │
│  - SQLite (`crawler.sqlite`, WAL + bundled FTS5 + 8 tables)          │
│  - Artifacts: .pdf, .json, .md, .txt, optional .html                 │
│  - Exports:   .jsonl, .csv, .parquet (Snappy-compressed Arrow)       │
└──────────────────────────────────────────────────────────────────────┘
```

---

## Prerequisites, Build & Installation

### Prerequisites

- **Rust toolchain**: `rustc` and `cargo` **1.85+** (edition 2021).
- **System build dependencies**: `pkg-config` and OpenSSL development headers (e.g., `libssl-dev` on Debian/Ubuntu) for `native-tls`. SQLite is bundled via `rusqlite` (`features = ["bundled"]`).
- **Chrome / Chromium (optional)**: Only required for live crawling commands (`browse`, `crawl`, `doc`, and live `retry-failed`). All offline research, mapping, Shepardizing, RAG, Web Explorer, `reparse`, `synthesize`, and export commands run without a browser.

### Build from Source

```bash
git clone https://github.com/chetankatke/indian-kanoon-crawler.git
cd indian-kanoon-crawler

# Build release binary
cargo build --release
# Output: ./target/release/ik-crawler

# Optionally run directly via Cargo
cargo run --release -- --help
```

---

## Quickstart Workflow

```bash
# 1. Verify browser discovery (for live crawling only)
ik-crawler cloak-info --json

# 2. Scrape a single judgment (saves PDF, JSON, Markdown, TXT, and clean HTML)
ik-crawler doc 1878796 --save-html

# 3. Map legacy criminal law sections to BNS/BNSS/BSA (and vice versa)
ik-crawler map-statute "Section 302 IPC" --json

# 4. Run cross-era FTS5 search offline
ik-crawler search-local "Section 302 IPC" --court "Supreme Court"

# 5. Compute Shepardizing precedent rollup & generate a lawyer-ready brief
ik-crawler shepardize 1878796
ik-crawler brief 1878796 --json

# 6. Index chunks for local Hybrid RAG and query with RRF fusion
ik-crawler index-rag --chunk-size 1200
ik-crawler rag-search "murder punishment" --mode hybrid -n 10

# 7. Launch the interactive Web Explorer & REST API
ik-crawler serve --host 127.0.0.1 --port 8080

# 8. Export judgments and dense vectors to Snappy Parquet
ik-crawler export --format parquet -f data/docs.parquet
ik-crawler export-embeddings --format parquet -f data/embeddings.parquet
```

---

## CLI Reference (`ik-crawler`)

Pass `-v` / `--verbose` globally for debug logging. Most research, diagnostic, and operational commands accept `--json` for structured machine-readable output.

### All Subcommands Overview

| Command | Category | Description |
|---|---|---|
| `browse` | Crawling | Explore courts and indexed year counts from `/browse/` |
| `crawl` | Crawling | Crawl by court, year, month, or search query |
| `doc` | Crawling | Scrape a single judgment by document ID |
| `retry-failed` | Crawling | Inspect, reset, or retry failed queue items & manifests with exponential backoff |
| `proxy-fetch` | Diagnostics | Fetch and optionally validate proxies from a public proxy list URL |
| `cloak-info` | Diagnostics | Show browser engine status and discovered Chromium/CloakBrowser binary |
| `search-local` | Research | Offline SQLite FTS5 search with optional statutory query expansion |
| `map-statute` | Research | Map IPC/CrPC/IEA sections ↔ BNS/BNSS/BSA equivalents |
| `brief` | Research | Generate a structured, lawyer-ready `CaseBrief` (with Shepard & LLM synthesis) |
| `topics` | Research | Classify a judgment into legal domains and topics |
| `similar` | Research | Find conceptually similar judgments via smoothed TF-IDF cosine similarity |
| `citation-lookup` | Research | Search judgments by exact or partial citation string |
| `graph` | Research | Show incoming and outgoing citation network with Shepard signal |
| `shepardize` | Research | Compute Shepardizing precedent treatment rollup and good-law status |
| `related-cases` | Research | List cases linked from a judgment via citation edges |
| `index-rag` | RAG / AI | Build or refresh chunked RAG index and dense vectors in SQLite |
| `rag-search` | RAG / AI | Hybrid dense + BM25 search with Reciprocal Rank Fusion (`hybrid`, `bm25`, `dense`) |
| `serve` | Web UI | Launch the Axum Legal AI Explorer web UI and REST API |
| `synthesize` | RAG / AI | Generate paragraph-grounded LLM case synthesis (`ollama`, `openai`, `gemini`) |
| `reparse` | Pipeline | Re-parse saved HTML/text offline and refresh FTS5, Shepard edges, and RAG |
| `stats` | Storage | Show SQLite database and crawl statistics |
| `audit` | Storage | Verify on-disk artifact integrity (missing files/PDFs) |
| `export` | Export | Export database records to `jsonl`, `csv`, or Snappy `parquet` |
| `export-embeddings` | Export | Export chunked corpus & vectors to `jsonl` or Snappy `parquet` |
| `dev-reset` | Storage | Delete crawl output directory and SQLite database for a clean run |

### Crawling, Diagnostics & Proxies

```bash
# Inspect discovered Chromium / cached CloakBrowser binary
ik-crawler cloak-info --json

# Browse courts & indexed years
ik-crawler browse
ik-crawler browse -c supremecourt

# Crawl by court/year/month or search query
ik-crawler crawl -c supremecourt -y 1950 -m 5 --limit 10 --delay-min 2.0 --delay-max 5.0
ik-crawler crawl -q "doctypes:supremecourt section 302 IPC" --limit 25 --date-wise --per-doc-subdir

# Scrape a single document
ik-crawler doc 1878796 --save-html
ik-crawler doc 1878796 --no-pdf --per-doc-subdir

# Fetch and validate proxies from a raw list URL
ik-crawler proxy-fetch -n 10 --validate
ik-crawler proxy-fetch --proxy-source-url https://example.com/proxies.txt --no-shuffle

# Retry failed crawl_queue items / browse manifests with exponential backoff
ik-crawler retry-failed --dry-run --json
ik-crawler retry-failed --reset-only --max-retries 3
ik-crawler retry-failed --target docs --backoff-base 1.5 --limit 20
```

### Offline Legal Research & Statutory Mapping

```bash
# Full-text SQLite FTS5 search (auto-expands IPC/CrPC/IEA <-> BNS/BNSS/BSA)
ik-crawler search-local "Section 302 IPC" --court "Supreme Court" --date-from 2020-01-01 --date-to 2025-12-31
ik-crawler search-local "BNS 103" --year 2024 --no-expand-statutes --json

# Statutory cross-mapper (160+ bidirectional provisions)
ik-crawler map-statute "u/s 482 CrPC, Section 65B IEA"
ik-crawler map-statute --code ipc --section 420
ik-crawler map-statute --list --json

# Case briefs, topics, TF-IDF similarity, citations, graph & Shepardizing
ik-crawler brief 1878796 --json
ik-crawler topics 1878796
ik-crawler similar 1878796 -n 5
ik-crawler citation-lookup "1950 AIR 27" -n 10
ik-crawler graph 1878796 --json
ik-crawler shepardize 1878796 --json
ik-crawler related-cases 1878796 -n 20
```

### Hybrid RAG, Web Explorer, LLM Synthesis & Reparse

```bash
# Build local 384-d RAG index (or pass --embedding-url for Ollama/OpenAI-compatible embeddings)
ik-crawler index-rag --chunk-size 1200 --force
ik-crawler index-rag --embedding-url http://127.0.0.1:11434/api/embeddings --embedding-model nomic-embed-text

# Run Hybrid (RRF), BM25-only, or Dense-only search
ik-crawler rag-search "Section 302 IPC murder" --mode hybrid -n 10 --json
ik-crawler rag-search "anticipatory bail" --mode dense --court "Supreme Court" --no-expand-statutes

# Start the Axum Legal AI Explorer web UI & REST API
ik-crawler serve --host 127.0.0.1 --port 8080

# Generate paragraph-grounded LLM case synthesis
ik-crawler synthesize 1878796 --provider ollama --model llama3.1 --json
OPENAI_API_KEY=... ik-crawler synthesize 1878796 --provider openai --model gpt-4o-mini
GEMINI_API_KEY=... ik-crawler synthesize 1878796 --provider gemini --model gemini-2.5-flash

# Re-parse saved HTML/text offline (all docs or a single --doc-id) and rebuild RAG index
ik-crawler reparse --reindex-rag --json
ik-crawler reparse --doc-id 1878796 --reindex-rag
```

### Storage Operations & Exports

```bash
ik-crawler stats --json
ik-crawler audit --json
ik-crawler export --format jsonl -f data/export.jsonl
ik-crawler export --format csv -f data/export.csv
ik-crawler export --format parquet -f data/docs.parquet
ik-crawler export-embeddings --format jsonl -f data/embeddings_corpus.jsonl --chunk-size 1200
ik-crawler export-embeddings --format parquet -f data/embeddings.parquet --chunk-size 1200
ik-crawler dev-reset --output-dir ./data
```

### `crawl` Options Reference

All flags below match `Commands::Crawl` in `src/cli.rs` verbatim:

| Flag | Description | Default |
|---|---|---|
| `-c`, `--court` | Court ID to crawl (repeatable, e.g. `supremecourt`, `delhi`) | `[]` |
| `-y`, `--year` | Single year to crawl | `None` |
| `--start-year` | Start year filter | `None` |
| `--end-year` | End year filter | `None` |
| `--date-from` | Start judgment date filter (`YYYY-MM-DD`) | `None` |
| `--date-to` | End judgment date filter (`YYYY-MM-DD`) | `None` |
| `-m`, `--month` | Month number `1`–`12` (repeatable) | `[]` |
| `-q`, `--query` | Search query (e.g. `'doctypes:supremecourt section 302'`) | `None` |
| `-n`, `--limit` | Maximum total documents to crawl | `None` (unlimited) |
| `--max-pages` | Maximum search pagination pages per query | `None` (unlimited) |
| `--workers` | Number of concurrent worker threads | `1` |
| `-o`, `--output-dir` | Output directory for artifacts and SQLite DB | `./data` |
| `--no-pdf` | Disable downloading PDF files | `false` |
| `--save-html` | Save clean standalone HTML files | `false` |
| `--html-only` | Save only HTML (skip PDF, text, Markdown, JSON) | `false` |
| `--date-wise` | Organize saved documents by judgment date (`YYYY/MM/DD`) | `false` |
| `--month-wise` | Organize saved documents by judgment month (`YYYY/MM`) | `false` |
| `--per-doc-subdir` | Store each document inside its own `<doc_id>/` subdirectory | `false` |
| `--headed` | Run browser in headed mode (visible window) | `false` |
| `--browser-binary` | Custom Chromium / CloakBrowser binary path | `None` |
| `--proxy` | HTTP or SOCKS5 proxy URL | `None` |
| `--proxy-source-url` | Raw proxy list URL | `None` |
| `--proxy-validate` | Validate proxies fetched from `--proxy-source-url` | `false` |
| `--proxy-pool-size` | Number of validated proxies to keep from source list | `5` |
| `--geoip` | Auto-detect locale and timezone from proxy | `false` |
| `--human-preset` | Behavioral pacing preset (`default` or `careful`) | `default` |
| `--timezone` | IANA timezone override (e.g. `Asia/Kolkata`) | `None` |
| `--locale` | BCP 47 locale override (e.g. `en-IN`) | `None` |
| `--no-humanize` | Disable humanize pacing flag | `false` |
| `--no-resume` | Do not skip previously crawled documents | `false` |
| `--delay-min` | Minimum randomized delay between requests (seconds) | `1.0` |
| `--delay-max` | Maximum randomized delay between requests (seconds) | `3.0` |

---

## Web Explorer & REST API

Start the server with `ik-crawler serve --host 127.0.0.1 --port 8080`. Routes implemented in `src/server.rs` (Axum 0.8 `{doc_id}` syntax):

| Method & Route | Query Parameters | Description |
|---|---|---|
| `GET /` | — | Embedded single-page Legal AI Explorer web UI |
| `GET /api/stats` | — | Database and crawl statistics (`StorageStats`) |
| `GET /api/search` | `q`, `mode` (`hybrid`\|`bm25`\|`dense`), `limit`, `court`, `year`, `expand_statutes` (`true`\|`false`) | Hybrid RAG search returning ranked `RagHit` items with Shepard signals |
| `GET /api/docs/{doc_id}` | — | Full stored `DocumentData` record |
| `GET /api/docs/{doc_id}/brief` | — | Lawyer-ready `CaseBrief` including statutory equivalents, Shepard signal, and cached LLM synthesis |
| `GET /api/docs/{doc_id}/graph` | — | Incoming and outgoing citation graph (`CitationGraph`) |
| `GET /api/docs/{doc_id}/shepard` | — | Detailed `ShepardReport` with treatment breakdown and citing authorities |
| `GET /api/statutes/map` | `q` | Bidirectional IPC/CrPC/IEA ↔ BNS/BNSS/BSA mapping lookup |

---

## Rust Library Usage

Import `indian_kanoon` directly in another Rust project:

```rust
use anyhow::Result;
use indian_kanoon::statute_mapper::parse_and_lookup;
use indian_kanoon::{
    HybridRagEngine, RagQueryOptions, RagSearchMode, StorageConfig, StorageManager,
};
use std::path::PathBuf;

fn main() -> Result<()> {
    // 1. Open existing SQLite corpus offline
    let storage = StorageManager::open(StorageConfig {
        output_dir: PathBuf::from("./data"),
        ..Default::default()
    })?;

    // 2. Map legacy criminal code provisions to BNS/BNSS/BSA
    for m in parse_and_lookup("Section 302 IPC, 482 CrPC") {
        println!(
            "{} {} -> {} {} ({})",
            m.query_code, m.query_section, m.equivalent_code, m.equivalent_section, m.title
        );
    }

    // 3. Check Shepardizing good-law signal
    let report = storage.get_shepard_report("1878796")?;
    println!("Signal: {}", report.good_law_signal);

    // 4. Run Hybrid Dense + BM25 search with Reciprocal Rank Fusion
    let rag = HybridRagEngine::default();
    let hits = rag.search(
        &storage,
        "Section 302 IPC murder",
        RagSearchMode::Hybrid,
        &RagQueryOptions {
            limit: 5,
            ..Default::default()
        },
    )?;
    for hit in hits {
        println!("[{}] {:.4} {}", hit.doc_id, hit.rrf_score, hit.title);
    }
    Ok(())
}
```

---

## Downstream Parquet Analytics

Both exported Parquet files use **Snappy compression**. `embeddings.parquet` stores dense vectors as Arrow `List<Float32>` (384-d when indexed with `LocalLegalEmbedder`).

```python
import duckdb
import polars as pl
from datasets import load_dataset

# HuggingFace datasets
ds = load_dataset("parquet", data_files={"train": "data/docs.parquet"})
print(ds["train"][0]["title"])

# Polars
docs_df = pl.read_parquet("data/docs.parquet")
emb_df = pl.read_parquet("data/embeddings.parquet")
print(docs_df.shape, emb_df.schema)

# DuckDB
rows = duckdb.sql("""
    SELECT court, count(*) AS n
    FROM 'data/docs.parquet'
    GROUP BY court
    ORDER BY n DESC
    LIMIT 10
""").fetchall()
print(rows)
```

---

## Output Folder Structure & SQLite Schema

### Disk Layout (`--output-dir ./data`)

Default layout vs optional `--per-doc-subdir`, `--month-wise`, and `--date-wise`:

```text
data/
├── crawler.sqlite                        # SQLite database (WAL + FTS5)
├── docs.parquet                          # Optional Snappy Parquet export
├── embeddings.parquet                    # Optional List<Float32> chunk export
└── supremecourt/
    └── 1950/                             # Default: <court>/<year>/
        ├── 1857950.pdf                   #   or with --month-wise: <court>/<YYYY>/<MM>/
        ├── 1857950.json                  #   or with --date-wise:  <court>/<YYYY>/<MM>/<DD>/
        ├── 1857950.md
        ├── 1857950.txt
        ├── 1857950.html                  #   (when --save-html or --html-only)
        └── 1857950/                      # When --per-doc-subdir is set
            ├── 1857950.pdf
            ├── 1857950.json
            ├── 1857950.md
            └── 1857950.txt
```

### SQLite Tables (`<output_dir>/crawler.sqlite`)

| Table | Type | Purpose |
|---|---|---|
| `crawl_queue` | Table | Queued/failed/completed document items with retry count and error messages |
| `crawl_manifests` | Table | Checkpointed `/browse/` and `/search/` pagination manifests for resumption |
| `documents` | Table | Structured judgment metadata, ISO-normalized dates, acts, sections, orders, and artifact paths |
| `documents_fts` | FTS5 Virtual | Full-text search index over title, court, and body (`porter unicode61`) |
| `document_citations` | Table | Directed citation edges with `relation_type`, `treatment`, and snippet `context` |
| `document_chunks` | Table | Chunked judgment text paired with serialized little-endian `f32` embedding `BLOB`s |
| `document_chunks_fts` | FTS5 Virtual | Chunk-level BM25 index for Hybrid RAG (`porter unicode61`) |
| `document_syntheses` | Table | Cached paragraph-grounded LLM syntheses with provider and model provenance |

---

## Project Layout

```text
src/
├── main.rs            # CLI entrypoint (`ik-crawler`)
├── lib.rs             # Public library exports (`indian_kanoon`)
├── cli.rs             # clap subcommands (25 commands), table & JSON formatting
├── config.rs          # CrawlerConfig / BrowserConfig / StorageConfig + validation
├── utils.rs           # Date parsing, ISO normalization, path sanitization
├── proxy_utils.rs     # Proxy list fetching, masking, concurrent validation
├── browser.rs         # Lazy headless_chrome CDP engine + fail-fast challenge check
├── hierarchy.rs       # /browse/ court, year, and month HTML parsers
├── search.rs          # /search/ URL builder & HTML parser
├── doc_parser.rs      # Judgment HTML/text extraction & clean HTML generator
├── storage.rs         # SQLite (WAL + FTS5) persistence, citations, RAG & reparse
├── ai_research.rs     # Legal topics, CaseBrief, chunking, smoothed TF-IDF similarity
├── statute_mapper.rs  # IPC/CrPC/IEA <-> BNS/BNSS/BSA cross-mapper & FTS5 expander
├── shepard.rs         # Court hierarchy, bench strength & GoodLawSignal rollup
├── rag.rs             # LocalLegalEmbedder (384-d), HttpEmbedder, RRF HybridRagEngine
├── server.rs          # Axum 0.8 REST API & embedded Legal AI Explorer UI
├── llm.rs             # Async Ollama / OpenAI / Gemini synthesis + [Para N] verifier
├── parquet_export.rs  # Snappy-compressed Arrow/Parquet exporters
└── crawler.rs         # Resumable orchestrator, worker pool & retry_failed backoff
tests/
├── phase1_tests.rs
├── phase2_statute_tests.rs
├── phase3_shepard_tests.rs
├── phase4_rag_server_tests.rs
├── phase5_llm_reparse_tests.rs
└── phase6_parquet_retry_tests.rs
```

---

## Testing & Code Quality

```bash
# Run all 6 integration test suites (20 tests)
cargo test --all-targets

# Lint with warnings denied
cargo clippy --all-targets -- -D warnings
```

---

## Responsible Crawling Guidelines

1. **Respect rate limits**: Use `--delay-min 2.0 --delay-max 5.0` and keep `--workers 1` for modest crawls.
2. **Resume instead of re-fetching**: Leave resume enabled (default) and use `retry-failed --dry-run` or `reparse` whenever re-extracting metadata offline.
3. **Honor anti-bot boundaries**: This tool intentionally stops with `BrowserError::ChallengeBlocked` on CAPTCHA/Turnstile pages; do not attempt to circumvent bot checks.
4. **Verify legal citations**: Always check AI-generated syntheses, statutory mappings, and Shepard signals against primary court records before relying on them in practice.

---

## Legal Disclaimer & License

This software is distributed in good faith solely for **educational, academic, and non-commercial research purposes**. Users assume full responsibility for configuring appropriate rate limits, complying with applicable terms of service and laws, and respecting data privacy requirements.

Licensed under the **MIT License**.
