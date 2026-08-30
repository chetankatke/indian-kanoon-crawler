# Indian Kanoon Web Crawler (CloakBrowser Stealth)

[![Python 3.9+](https://img.shields.io/badge/python-3.9+-blue.svg)](https://www.python.org/)
[![CloakBrowser](https://img.shields.io/badge/anti--bot-CloakBrowser-brightgreen.svg)](https://github.com/CloakHQ/cloakbrowser)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

A high-performance, stealth web crawler and scraper for [Indian Kanoon](https://indiankanoon.org/browse/) built with [CloakBrowser](https://github.com/CloakHQ/cloakbrowser) (C++ source-level patched Chromium for Cloudflare and bot detection evasion) and inspired by [Awesome-SSP/indian-kanoon-crawler](https://github.com/Awesome-SSP/indian-kanoon-crawler).

> ⚠️ **DISCLAIMER: FOR EDUCATIONAL & RESEARCH PURPOSES ONLY**
> 
> This repository and its tools are developed solely for **academic, educational, and legal informatics research**. 
> - Users are strictly responsible for adhering to Indian Kanoon's terms of service, robots.txt policies, and applicable local and international laws.
> - Please use responsible rate limits (`--delay-min` / `--delay-max`) to avoid placing unnecessary load on servers.
> - The authors and maintainers accept no liability for any misuse, unauthorized data collection, or service disruptions caused by the use of this software.

---

## 🚀 Key Features

- 🥷 **Stealth & Anti-Bot Evasion**: Uses **CloakBrowser** with 71 C++ source-level fingerprint patches and `humanize=True` natural behavioral simulation (Bézier mouse paths, natural keystroke timing, realistic scroll patterns) to bypass Cloudflare Turnstile without triggers.
- 🏛️ **Full Browse Taxonomy Traversal**: Automatically navigates `https://indiankanoon.org/browse/` across **60+ Courts & Tribunals** (Supreme Court, High Courts, District Courts, Tribunals, Debates, Law Commission Reports) down to Year and Month granularity.
- 📄 **Official PDF Downloads**: Automatically downloads original court case PDFs via document action triggers with fallback high-fidelity PDF rendering.
- 📊 **Structured Metadata & Text Extraction**: Extracts clean case title, court source, bench / judges, equivalent citations, judgment date, cited-by counts, and full judgment text in **Markdown**, **Plain Text**, and **JSON**.
- 🔄 **State Resumption & Deduplication**: SQLite-backed state and queue management. Crawls can be safely interrupted and resumed at any time with automatic deduplication.
- 🌐 **Proxy & GeoIP Support**: Native support for HTTP and SOCKS5 residential proxies with automatic timezone/locale synchronization via `geoip`.
- 💻 **Rich CLI & Python API**: Beautiful interactive command-line interface with tables, progress indicators, statistics dashboards, and a clean Python library API.

---

## 🏗️ Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                 CLI Interface (`run.py`)                    │
│   (Commands: browse, crawl, doc, stats, export)             │
└──────────────────────────────┬──────────────────────────────┘
                               │
                               ▼
┌─────────────────────────────────────────────────────────────┐
│             IndianKanoonCrawler Orchestrator                │
│   - Queue management & state checkpointing                  │
│   - Rate limiting, jitter & randomized human delays         │
│   - Error recovery & deduplication check                    │
└───────┬──────────────────────┬──────────────────────┬───────┘
        │                      │                      │
        ▼                      ▼                      ▼
┌────────────────┐    ┌─────────────────┐    ┌────────────────┐
│HierarchyExplore│    │  SearchScraper  │    │ DocumentParser │
│ (/browse/...)  │    │  (/search/...)  │    │  (/doc/...)    │
└───────┬────────┘    └────────┬────────┘    └────────┬───────┘
        │                      │                      │
        └──────────────────────┼──────────────────────┘
                               │
                               ▼
┌─────────────────────────────────────────────────────────────┐
│                 CloakBrowser Stealth Engine                 │
│   - Source-level C++ patched Chromium                       │
│   - `humanize=True` natural interaction simulation          │
│   - Cloudflare / Turnstile anti-bot bypass                  │
│   - Proxy (HTTP/SOCKS5) and session persistence support     │
└──────────────────────────────┬──────────────────────────────┘
                               │
                               ▼
┌─────────────────────────────────────────────────────────────┐
│                  Storage & Export (`data/`)                 │
│   - SQLite DB (`crawler.sqlite`) for state & search indexing│
│   - `<court>/<year>/<doc_id>/<doc_id>.pdf`                  │
│   - `<court>/<year>/<doc_id>/<doc_id>.json`                 │
│   - `<court>/<year>/<doc_id>/<doc_id>.md`                   │
│   - `<court>/<year>/<doc_id>/<doc_id>.txt`                  │
└─────────────────────────────────────────────────────────────┘
```

---

## 📦 Installation

```bash
# Clone or navigate to the repository
git clone https://github.com/your-username/indian-kanoon-crawler.git
cd indian-kanoon-crawler

# Create virtual environment
python3 -m venv .venv
source .venv/bin/activate  # On Windows: .venv\Scripts\activate

# Install dependencies
pip install -r requirements.txt
```

> **Note:** On first launch, CloakBrowser automatically downloads and verifies its stealth Chromium binary (~200MB, cached locally).

---

## 🖥️ Command-Line Interface (CLI)

### 1. Browse Courts & Taxonomy

Inspect available courts, tribunals, and document counts:

```bash
# List all 60+ courts and tribunals from /browse/
python run.py browse

# List all available years and document counts for a specific court
python run.py browse -c supremecourt
python run.py browse -c delhi
python run.py browse -c bombay
```

### 2. Crawl by Court, Year, and Month

```bash
# Crawl Supreme Court judgments for year 1950 (Month 5 = May), max 10 documents
python run.py crawl -c supremecourt -y 1950 -m 5 --limit 10

# Crawl multiple courts across a year range
python run.py crawl -c supremecourt -c bombay --start-year 1960 --end-year 1965 --limit 100

# Crawl with custom delays to respect server rate limits
python run.py crawl -c supremecourt -y 2020 --delay-min 2.0 --delay-max 5.0
```

### 3. Crawl by Search Query

```bash
# Search by keyword/topic across Indian Kanoon
python run.py crawl -q "cyber crime" --limit 50

# Specific doctypes and legal section search
python run.py crawl -q "doctypes:supremecourt section 302 IPC" --limit 25
```

### 4. Scrape a Single Document

```bash
# Scrape document by ID and download its official PDF
python run.py doc 1878796

# Scrape without PDF (metadata + text only)
python run.py doc 1878796 --no-pdf
```

### 5. Offline Full-Text Search (FTS5)

Search your downloaded judgments database locally without touching the network:

```bash
# Search by keyword or phrase with instant highlighted snippets
python run.py search-local "fundamental rights"
python run.py search-local "Madras" --limit 5
```

### 6. Check Statistics & Export Data

```bash
# View database statistics and top courts
python run.py stats

# Inspect CloakBrowser stealth engine status and binary info
python run.py cloak-info

# Export all scraped judgments to JSONL or CSV
python run.py export --format jsonl -f data/export.jsonl
python run.py export --format csv -f data/export.csv
```

---

## ⚙️ CLI Options Reference

| Option | Flag | Description | Default |
|---|---|---|---|
| `--court` | `-c` | Court ID (e.g. `supremecourt`, `delhi`, `bombay`) | All |
| `--year` | `-y` | Specific year to crawl | None |
| `--start-year` | | Start year range filter | None |
| `--end-year` | | End year range filter | None |
| `--month` | `-m` | Month number (`1` = Jan, `12` = Dec, repeatable) | All |
| `--query` | `-q` | Search query or legal expression | None |
| `--limit` | `-n` | Maximum total documents to crawl | Unlimited |
| `--max-pages` | | Maximum search pagination pages | Unlimited |
| `--output-dir`| `-o` | Base directory for data, PDFs, and database | `./data` |
| `--no-pdf` | | Disable downloading PDF files | `False` |
| `--save-html` | | Save raw HTML alongside metadata | `False` |
| `--headless` / `--headed` | | Run headless or show browser window | `--headless` |
| `--proxy` | | HTTP/SOCKS5 proxy URL (`http://user:pass@host:port`) | `None` |
| `--geoip` | | Auto-match timezone & locale to proxy IP | `False` |
| `--no-humanize` | | Disable human-like cursor and scroll simulation | `False` |
| `--no-resume` | | Do not skip already-crawled documents | `False` |
| `--delay-min` | | Minimum randomized delay between requests (seconds) | `1.0` |
| `--delay-max` | | Maximum randomized delay between requests (seconds) | `3.0` |

---

## 🐍 Python Library API

You can also use `indian_kanoon` as a Python module in your own scripts or pipelines:

```python
from indian_kanoon import (
    IndianKanoonCrawler,
    CrawlerConfig,
    BrowserConfig,
    StorageConfig,
)

# 1. Configure crawler
config = CrawlerConfig(
    courts=["supremecourt"],
    start_year=1950,
    end_year=1950,
    months=[1],
    max_docs=10,
    browser=BrowserConfig(
        headless=True,
        humanize=True,
    ),
    storage=StorageConfig(
        output_dir="./my_dataset",
        save_pdf=True,
    ),
)

# 2. Run crawl
with IndianKanoonCrawler(config) as crawler:
    # Crawl browse hierarchy
    total = crawler.crawl_browse()
    print(f"Scraped {total} judgments")

    # Scrape a specific single doc
    doc = crawler.scrape_document("1878796")
    if doc:
        print(f"Title: {doc.title}")
        print(f"Bench: {doc.bench}")
        print(f"PDF: {doc.pdf_filename}")
```

---

## 📂 Output Folder Structure

```
data/
├── crawler.sqlite                   # SQLite database (metadata & crawl queue)
├── export.jsonl                     # Exported dataset (if exported)
└── supremecourt/
    └── 1950/
        └── 1857950/
            ├── 1857950.pdf          # Official Court PDF
            ├── 1857950.json         # Structured metadata (Title, Bench, Date, Citations)
            ├── 1857950.md           # Formatted Markdown of judgment
            └── 1857950.txt          # Plain text judgment body
```

---

## 🛡️ Anti-Bot Best Practices

1. **Humanize**: Always keep `humanize=True` enabled (default) for realistic mouse curves, timing jitter, and scroll behavior.
2. **Rate Limiting**: Use `--delay-min 2.0 --delay-max 5.0` when performing larger crawls to respect Indian Kanoon servers.
3. **Residential Proxies**: If scraping large archives from data centers or cloud VMs, pass a residential proxy via `--proxy "http://user:pass@host:port" --geoip`.

---

## ⚖️ Legal Disclaimer

This software is distributed in good faith solely for **educational, academic, and non-commercial research purposes**. The creators do not encourage or endorse any scraping activity that violates applicable terms of service or laws. Users assume full responsibility for configuring appropriate rate limiting, adhering to legal boundaries, and respecting data privacy principles.

---

## 📜 License

This project is licensed under the MIT License.
