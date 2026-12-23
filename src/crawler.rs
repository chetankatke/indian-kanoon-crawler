//! Master crawler orchestrating hierarchy discovery, search pagination,
//! resumable manifests, date-window filtering, and document scraping.

use crate::browser::{BrowserError, BrowserManager};
use crate::config::CrawlerConfig;
use crate::doc_parser::{DocumentData, DocumentParser};
use crate::hierarchy::HierarchyExplorer;
use crate::search::SearchScraper;
use crate::storage::StorageManager;
use crate::utils::parse_judgment_date;
use anyhow::Result;
use chrono::NaiveDate;
use serde_json::json;
use std::collections::HashSet;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::thread;
use tracing::{error, info, warn};

const MONTH_NAMES: [&str; 12] = [
    "january", "february", "march", "april", "may", "june",
    "july", "august", "september", "october", "november", "december",
];

/// Orchestrates Indian Kanoon browsing, search crawling, and single-document scraping.
pub struct IndianKanoonCrawler {
    pub config: CrawlerConfig,
    pub browser_mgr: BrowserManager,
    pub storage: Arc<StorageManager>,
    pub hierarchy: HierarchyExplorer,
    pub search: SearchScraper,
    pub doc_parser: DocumentParser,
    stopped: Arc<AtomicBool>,
}

impl IndianKanoonCrawler {
    pub fn new(config: CrawlerConfig) -> Result<Self> {
        config.validate()?;
        let storage = Arc::new(StorageManager::open(config.storage.clone())?);
        let browser_mgr = BrowserManager::new(config.browser.clone());
        let hierarchy = HierarchyExplorer::new(&config.base_url);
        let search = SearchScraper::new(&config.base_url);
        let doc_parser = DocumentParser::new(&config.base_url);
        Ok(Self {
            config,
            browser_mgr,
            storage,
            hierarchy,
            search,
            doc_parser,
            stopped: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn close(&mut self) {
        self.browser_mgr.close();
    }

    /// Crawl Indian Kanoon's `/browse/` hierarchy filtered by courts, years, and months.
    pub fn crawl_browse(&mut self) -> Result<usize> {
        info!("Starting browse hierarchy crawl...");
        if self.config.resume {
            let pending_before = self.storage.get_pending_manifests()?.len();
            info!(
                "Resume enabled: {} crawl manifest(s) pending or failed before start",
                pending_before
            );
        }

        let mut all_courts = match self.hierarchy.get_all_courts(&mut self.browser_mgr) {
            Ok(c) => c,
            Err(e @ BrowserError::ChallengeBlocked(_)) => {
                if self.browser_mgr.proxy_blocked {
                    warn!("Browse root blocked via proxy; retrying once without proxy.");
                    self.browser_mgr.restart_without_proxy()?;
                    self.hierarchy.get_all_courts(&mut self.browser_mgr)?
                } else {
                    return Err(e.into());
                }
            }
            Err(e) => return Err(e.into()),
        };

        if all_courts.is_empty() {
            error!("No courts discovered from /browse/");
            return Ok(0);
        }

        if !self.config.courts.is_empty() {
            let filter: HashSet<String> = self.config.courts.iter().map(|c| c.to_lowercase()).collect();
            all_courts.retain(|c| filter.contains(&c.court_id.to_lowercase()));
        }

        info!("Selected {} court(s) to process", all_courts.len());

        let mut jobs = Vec::new();
        for court in &all_courts {
            if self.stopped.load(Ordering::Relaxed) {
                break;
            }
            info!("Exploring court: {} ({})", court.name, court.court_id);
            let mut years = self.hierarchy.get_court_years(&mut self.browser_mgr, &court.court_id)?;
            if let Some(sy) = self.config.start_year {
                years.retain(|y| y.year >= sy);
            }
            if let Some(ey) = self.config.end_year {
                years.retain(|y| y.year <= ey);
            }
            info!("Court {} has {} matching year(s)", court.court_id, years.len());

            for y_info in years {
                if self.stopped.load(Ordering::Relaxed) {
                    break;
                }
                let mut months = self
                    .hierarchy
                    .get_year_months(&mut self.browser_mgr, &court.court_id, y_info.year)
                    .unwrap_or_default();

                if !self.config.months.is_empty() {
                    let target_names: HashSet<&str> = self
                        .config
                        .months
                        .iter()
                        .filter_map(|&m| MONTH_NAMES.get((m as usize).checked_sub(1)?).copied())
                        .collect();
                    months.retain(|m| target_names.contains(m.month_name.to_lowercase().as_str()));
                }

                if !months.is_empty() {
                    for m_info in months {
                        let query = if m_info.search_query.is_empty() {
                            format!("doctypes:{} year:{}", court.court_id, y_info.year)
                        } else {
                            m_info.search_query
                        };
                        let key = build_manifest_key(&court.court_id, y_info.year, &query);
                        jobs.push((key, query, court.court_id.clone(), y_info.year.to_string()));
                    }
                } else {
                    let query = format!("doctypes:{} year:{}", court.court_id, y_info.year);
                    let key = build_manifest_key(&court.court_id, y_info.year, &query);
                    jobs.push((key, query, court.court_id.clone(), y_info.year.to_string()));
                }
            }
        }

        for (manifest_key, query, court_folder, year_folder) in &jobs {
            self.storage.enqueue_manifest(
                manifest_key,
                "browse_query",
                &json!({
                    "query": query,
                    "court_folder": court_folder,
                    "year_folder": year_folder,
                    "last_page": 0,
                }),
            )?;
        }

        type PendingBrowseJob = (String, String, Option<String>, Option<String>, usize);
        let pending_manifests = self.storage.get_pending_manifests()?;
        let pending_jobs: Vec<PendingBrowseJob> = pending_manifests
            .into_iter()
            .filter(|m| m.item_type == "browse_query")
            .filter_map(|m| {
                let payload: serde_json::Value = serde_json::from_str(&m.payload).ok()?;
                let query = payload.get("query")?.as_str()?.to_string();
                let court = payload
                    .get("court_folder")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
                let year = payload
                    .get("year_folder")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
                let start_page = payload.get("last_page").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                Some((m.manifest_key, query, court, year, start_page))
            })
            .collect();

        info!(
            "Prepared {} browse job(s); {} pending/failed job(s) will run",
            jobs.len(),
            pending_jobs.len()
        );

        let mut total_scraped = 0usize;
        for (manifest_key, query, court_folder, year_folder, start_page) in pending_jobs {
            if self.stopped.load(Ordering::Relaxed) {
                break;
            }
            let remaining = self.config.max_docs.map(|m| m.saturating_sub(total_scraped));
            if remaining == Some(0) {
                break;
            }
            match self.crawl_search_query_inner(
                &query,
                court_folder.as_deref(),
                year_folder.as_deref(),
                Some(&manifest_key),
                start_page,
                remaining,
            ) {
                Ok(count) => {
                    total_scraped += count;
                    self.storage
                        .mark_manifest(&manifest_key, "completed", count, None)?;
                }
                Err(e) => {
                    error!("Browse job failed for {}: {}", manifest_key, e);
                    self.storage
                        .mark_manifest(&manifest_key, "failed", 0, Some(&e.to_string()))?;
                    if e.to_string().contains("Anti-bot or CAPTCHA challenge") {
                        return Err(e);
                    }
                }
            }
            if let Some(max_docs) = self.config.max_docs {
                if total_scraped >= max_docs {
                    info!("Reached maximum doc limit ({})", max_docs);
                    break;
                }
            }
        }

        Ok(total_scraped)
    }

    /// Execute a search query and download matching documents across paginated results.
    pub fn crawl_search_query(
        &mut self,
        query: &str,
        court_folder: Option<&str>,
        year_folder: Option<&str>,
        manifest_key: Option<&str>,
        start_page: usize,
    ) -> Result<usize> {
        self.crawl_search_query_inner(
            query,
            court_folder,
            year_folder,
            manifest_key,
            start_page,
            self.config.max_docs,
        )
    }

    fn crawl_search_query_inner(
        &mut self,
        query: &str,
        court_folder: Option<&str>,
        year_folder: Option<&str>,
        manifest_key: Option<&str>,
        start_page: usize,
        limit_override: Option<usize>,
    ) -> Result<usize> {
        info!("Crawling search query: '{}'", query);
        let mut page_num = start_page;
        let mut seen_ids = HashSet::new();
        let mut pending_items = Vec::new();
        let doc_limit = limit_override.or(self.config.max_docs);

        loop {
            if self.stopped.load(Ordering::Relaxed) {
                break;
            }
            if let Some(max_p) = self.config.max_pages_per_query {
                if page_num >= max_p {
                    info!("Reached max_pages ({}) for query '{}'", max_p, query);
                    break;
                }
            }

            let url = self.search.build_search_url(query, page_num);
            info!("Scraping search page {}: {}", page_num, url);
            let html = self.browser_mgr.fetch_page_html(&url, 3)?;
            let items = self.search.parse_search_html(&html);
            if items.is_empty() {
                info!("No items found on page {} for '{}'. Ending pagination.", page_num, query);
                break;
            }

            let mut new_found = false;
            for item in items {
                if seen_ids.insert(item.doc_id.clone()) {
                    new_found = true;
                    pending_items.push(item);
                    if let Some(lim) = doc_limit {
                        if pending_items.len() >= lim {
                            break;
                        }
                    }
                }
            }

            if let Some(mk) = manifest_key {
                self.storage.update_manifest_payload(
                    mk,
                    &json!({
                        "query": query,
                        "court_folder": court_folder,
                        "year_folder": year_folder,
                        "last_page": page_num + 1,
                        "ended": !new_found,
                    }),
                )?;
            }

            if !new_found {
                break;
            }
            if let Some(lim) = doc_limit {
                if pending_items.len() >= lim {
                    break;
                }
            }

            page_num += 1;
            BrowserManager::sleep_random(self.config.delay_min, self.config.delay_max);
        }

        // Filter already-crawled documents if resume is enabled
        let mut to_scrape = Vec::new();
        for item in pending_items {
            if self.config.resume && self.storage.is_document_crawled(&item.doc_id)? {
                info!("Doc {} already crawled, skipping.", item.doc_id);
                continue;
            }
            to_scrape.push(item);
        }

        if to_scrape.is_empty() {
            return Ok(0);
        }

        if self.config.workers > 1 && to_scrape.len() > 1 {
            self.scrape_items_concurrent(to_scrape, court_folder, year_folder)
        } else {
            let mut scraped = 0usize;
            for item in to_scrape {
                if self.stopped.load(Ordering::Relaxed) {
                    break;
                }
                let cf = court_folder.or(item.court.as_deref());
                match self.scrape_document(&item.doc_id, cf, year_folder) {
                    Ok(Some(doc)) => {
                        scraped += 1;
                        info!(
                            "[{}] Successfully scraped: {} ({})",
                            scraped,
                            doc.title.chars().take(60).collect::<String>(),
                            doc.doc_id
                        );
                    }
                    Ok(None) => {}
                    Err(e) => {
                        if e.to_string().contains("Anti-bot or CAPTCHA challenge") {
                            return Err(e);
                        }
                    }
                }
                BrowserManager::sleep_random(self.config.delay_min, self.config.delay_max);
            }
            Ok(scraped)
        }
    }

    fn scrape_items_concurrent(
        &self,
        items: Vec<crate::search::SearchResultItem>,
        court_folder: Option<&str>,
        year_folder: Option<&str>,
    ) -> Result<usize> {
        let workers = self.config.workers.min(items.len()).max(1);
        info!("Dispatching {} document(s) across {} worker(s)", items.len(), workers);

        let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(items)));
        let scraped = Arc::new(AtomicUsize::new(0));
        let stopped = Arc::clone(&self.stopped);
        let challenge_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let st = Arc::clone(&self.storage);
            let done_count = Arc::clone(&scraped);
            let stop_flag = Arc::clone(&stopped);
            let err_slot = Arc::clone(&challenge_err);
            let cfg = self.config.clone();
            let cf_owned = court_folder.map(ToString::to_string);
            let yf_owned = year_folder.map(ToString::to_string);

            handles.push(thread::spawn(move || {
                let mut local_browser = BrowserManager::new(cfg.browser.clone());
                let parser = DocumentParser::new(&cfg.base_url);
                while !stop_flag.load(Ordering::Relaxed) {
                    let next = {
                        let mut guard = q.lock().unwrap_or_else(|e| e.into_inner());
                        guard.pop_front()
                    };
                    let Some(item) = next else {
                        break;
                    };
                    let cf = cf_owned.as_deref().or(item.court.as_deref());
                    match scrape_single_with_deps(
                        &cfg,
                        &mut local_browser,
                        &parser,
                        &st,
                        &item.doc_id,
                        cf,
                        yf_owned.as_deref(),
                    ) {
                        Ok(Some(_)) => {
                            done_count.fetch_add(1, Ordering::Relaxed);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            if e.to_string().contains("Anti-bot or CAPTCHA challenge") {
                                stop_flag.store(true, Ordering::Relaxed);
                                let mut slot = err_slot.lock().unwrap_or_else(|e| e.into_inner());
                                *slot = Some(e.to_string());
                                break;
                            }
                        }
                    }
                    BrowserManager::sleep_random(cfg.delay_min, cfg.delay_max);
                }
                local_browser.close();
            }));
        }

        for h in handles {
            let _ = h.join();
        }

        if let Some(msg) = challenge_err.lock().unwrap_or_else(|e| e.into_inner()).take() {
            anyhow::bail!(msg);
        }
        Ok(scraped.load(Ordering::Relaxed))
    }

    /// Fetch, parse, optionally download PDF, date-filter, and persist a single document.
    pub fn scrape_document(
        &mut self,
        doc_id: &str,
        court_folder: Option<&str>,
        year_folder: Option<&str>,
    ) -> Result<Option<DocumentData>> {
        scrape_single_with_deps(
            &self.config,
            &mut self.browser_mgr,
            &self.doc_parser,
            &self.storage,
            doc_id,
            court_folder,
            year_folder,
        )
    }

    /// Helper to check whether a judgment date falls inside `date_from..=date_to`.
    pub fn doc_in_date_window(&self, judgment_date: Option<&str>) -> bool {
        doc_in_date_window(&self.config, judgment_date)
    }

    /// Retry failed `crawl_queue` document items and/or failed `crawl_manifests` entries
    /// with exponential backoff. `dry_run` and `reset_only` execute offline without launching Chrome.
    pub fn retry_failed(&mut self, opts: &RetryOptions) -> Result<RetryReport> {
        let want_docs = matches!(opts.target, RetryTarget::All | RetryTarget::Docs);
        let want_manifests = matches!(opts.target, RetryTarget::All | RetryTarget::Manifests);

        let failed_docs = if want_docs {
            self.storage
                .get_failed_queue_items(Some("doc"), opts.max_retries, opts.limit)?
        } else {
            Vec::new()
        };
        let failed_manifests = if want_manifests {
            self.storage.get_failed_manifests(opts.limit)?
        } else {
            Vec::new()
        };

        let mut report = RetryReport {
            eligible_docs: failed_docs.len(),
            eligible_manifests: failed_manifests.len(),
            ..Default::default()
        };

        if opts.dry_run {
            return Ok(report);
        }

        if opts.reset_only {
            let (rd, rm) = self
                .storage
                .reset_failed_items(want_docs, want_manifests, opts.max_retries)?;
            report.reset_docs = rd;
            report.reset_manifests = rm;
            return Ok(report);
        }

        // Live retry for failed document queue items
        for row in failed_docs {
            if self.stopped.load(Ordering::Relaxed) {
                break;
            }
            let payload: serde_json::Value = serde_json::from_str(&row.payload).unwrap_or_default();
            let Some(doc_id) = payload
                .get("doc_id")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
            else {
                continue;
            };
            let wait_s = compute_exponential_backoff(opts.backoff_base_secs, row.retries.max(0) as u32, 0.25);
            if wait_s > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(wait_s));
            }
            report.retried_docs += 1;
            match self.scrape_document(&doc_id, None, None) {
                Ok(Some(_)) => {
                    report.succeeded_docs += 1;
                    self.storage.record_queue_retry(&row.key, "completed", None)?;
                }
                Ok(None) => {
                    self.storage.record_queue_retry(&row.key, "completed", None)?;
                }
                Err(e) => {
                    let msg = e.to_string();
                    self.storage
                        .record_queue_retry(&row.key, "failed", Some(&msg))?;
                    if msg.contains("Anti-bot or CAPTCHA challenge") {
                        return Err(e);
                    }
                }
            }
        }

        // Live retry for failed browse manifests
        for manifest in failed_manifests {
            if self.stopped.load(Ordering::Relaxed) {
                break;
            }
            let payload: serde_json::Value =
                serde_json::from_str(&manifest.payload).unwrap_or_default();
            let Some(query) = payload.get("query").and_then(|v| v.as_str()) else {
                continue;
            };
            let court_folder = payload.get("court_folder").and_then(|v| v.as_str());
            let year_folder = payload.get("year_folder").and_then(|v| v.as_str());
            let start_page = payload.get("last_page").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

            let wait_s = compute_exponential_backoff(opts.backoff_base_secs, 0, 0.25);
            if wait_s > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(wait_s));
            }
            report.retried_manifests += 1;
            match self.crawl_search_query_inner(
                query,
                court_folder,
                year_folder,
                Some(&manifest.manifest_key),
                start_page,
                self.config.max_docs,
            ) {
                Ok(cnt) => {
                    report.succeeded_manifests += 1;
                    self.storage
                        .mark_manifest(&manifest.manifest_key, "completed", cnt, None)?;
                }
                Err(e) => {
                    let msg = e.to_string();
                    self.storage
                        .mark_manifest(&manifest.manifest_key, "failed", 0, Some(&msg))?;
                    if msg.contains("Anti-bot or CAPTCHA challenge") {
                        return Err(e);
                    }
                }
            }
        }

        Ok(report)
    }
}

/// Target scope for `retry-failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RetryTarget {
    All,
    Docs,
    Manifests,
}

impl RetryTarget {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_lowercase().as_str() {
            "all" => Ok(RetryTarget::All),
            "docs" | "doc" => Ok(RetryTarget::Docs),
            "manifests" | "manifest" => Ok(RetryTarget::Manifests),
            other => anyhow::bail!("Invalid retry target '{}': expected all, docs, or manifests", other),
        }
    }
}

/// Options controlling retry-queue inspection, reset, or live re-crawling.
#[derive(Debug, Clone)]
pub struct RetryOptions {
    pub target: RetryTarget,
    pub max_retries: i64,
    pub backoff_base_secs: f64,
    pub limit: usize,
    pub reset_only: bool,
    pub dry_run: bool,
}

impl Default for RetryOptions {
    fn default() -> Self {
        Self {
            target: RetryTarget::All,
            max_retries: 3,
            backoff_base_secs: 1.5,
            limit: 50,
            reset_only: false,
            dry_run: false,
        }
    }
}

/// Summary of a `retry-failed` execution.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RetryReport {
    pub eligible_docs: usize,
    pub eligible_manifests: usize,
    pub retried_docs: usize,
    pub succeeded_docs: usize,
    pub retried_manifests: usize,
    pub succeeded_manifests: usize,
    pub reset_docs: usize,
    pub reset_manifests: usize,
}

/// Compute exponential backoff `base_secs * 2^min(retries, 10) + jitter_secs`.
pub fn compute_exponential_backoff(base_secs: f64, retries: u32, jitter_secs: f64) -> f64 {
    base_secs.max(0.0) * 2_f64.powi(retries.min(10) as i32) + jitter_secs.max(0.0)
}

pub(crate) fn scrape_single_with_deps(
    config: &CrawlerConfig,
    browser_mgr: &mut BrowserManager,
    doc_parser: &DocumentParser,
    storage: &StorageManager,
    doc_id: &str,
    court_folder: Option<&str>,
    year_folder: Option<&str>,
) -> Result<Option<DocumentData>> {
    let doc_key = format!("doc:{}", doc_id);
    storage.enqueue_item("doc", &doc_key, &json!({ "doc_id": doc_id }))?;

    let staging_dir = storage.get_doc_dir(doc_id, court_folder, year_folder, None)?;
    let doc_res = doc_parser.fetch_and_parse_document(
        browser_mgr,
        doc_id,
        config.storage.save_pdf,
        Some(&staging_dir),
        config.storage.save_raw_html,
    );

    let doc_data = match doc_res {
        Ok(d) => d,
        Err(e) => {
            let _ = storage.mark_queue_item(&doc_key, "failed", Some(&e.to_string()));
            return Err(e.into());
        }
    };

    let staged_pdf = doc_data
        .pdf_filename
        .as_ref()
        .filter(|_| doc_data.pdf_downloaded)
        .map(|fname| staging_dir.join(fname));

    if !doc_in_date_window(config, doc_data.judgment_date.as_deref()) {
        info!("Doc {} outside requested date window, skipping save.", doc_data.doc_id);
        if let Some(ref p) = staged_pdf {
            let _ = std::fs::remove_file(p);
        }
        storage.mark_queue_item(&doc_key, "completed", None)?;
        return Ok(None);
    }

    storage.save_document(
        &doc_data,
        court_folder,
        year_folder,
        staged_pdf.as_deref(),
    )?;
    storage.mark_queue_item(&doc_key, "completed", None)?;
    Ok(Some(doc_data))
}

fn doc_in_date_window(config: &CrawlerConfig, judgment_date: Option<&str>) -> bool {
    let Some(parsed) = parse_judgment_date(judgment_date) else {
        return true;
    };
    if let Some(ref df) = config.date_from {
        if let Ok(lower) = NaiveDate::parse_from_str(df.trim(), "%Y-%m-%d") {
            if parsed < lower {
                return false;
            }
        }
    }
    if let Some(ref dt) = config.date_to {
        if let Ok(upper) = NaiveDate::parse_from_str(dt.trim(), "%Y-%m-%d") {
            if parsed > upper {
                return false;
            }
        }
    }
    true
}

fn build_manifest_key(court_id: &str, year: i32, query: &str) -> String {
    let safe_query = query.replace(' ', "_");
    format!("browse:{}:{}:{}", court_id, year, safe_query)
}
