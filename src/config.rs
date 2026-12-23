//! Configuration models and validation for Indian Kanoon Crawler.

use anyhow::{bail, Result};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Configuration for the CDP browser engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserConfig {
    pub headless: bool,
    pub humanize: bool,
    pub human_preset: String,
    pub proxy: Option<String>,
    pub proxy_source_url: Option<String>,
    pub proxy_validate: bool,
    pub proxy_pool_size: usize,
    pub proxy_cache_path: Option<PathBuf>,
    pub proxy_background_refresh: bool,
    pub geoip: bool,
    pub license_key: Option<String>,
    pub persistent_profile_dir: Option<String>,
    pub timezone: Option<String>,
    pub locale: Option<String>,
    pub browser_binary: Option<PathBuf>,
    pub browser_version: Option<String>,
    pub release_channel: Option<String>,
    pub extra_args: Vec<String>,
    pub timeout_ms: u64,
    pub stealth_args: bool,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            headless: true,
            humanize: true,
            human_preset: "default".to_string(),
            proxy: None,
            proxy_source_url: None,
            proxy_validate: false,
            proxy_pool_size: 5,
            proxy_cache_path: None,
            proxy_background_refresh: true,
            geoip: false,
            license_key: None,
            persistent_profile_dir: None,
            timezone: None,
            locale: None,
            browser_binary: None,
            browser_version: None,
            release_channel: None,
            extra_args: Vec::new(),
            timeout_ms: 30_000,
            stealth_args: true,
        }
    }
}

/// Configuration for filesystem and SQLite storage.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageConfig {
    pub output_dir: PathBuf,
    pub db_path: Option<PathBuf>,
    pub save_pdf: bool,
    pub save_raw_html: bool,
    pub save_text: bool,
    pub save_markdown: bool,
    pub save_json: bool,
    pub organize_by_judgment_date: bool,
    pub organize_by_judgment_month: bool,
    pub per_doc_subdir: bool,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            output_dir: PathBuf::from("./data"),
            db_path: None,
            save_pdf: true,
            save_raw_html: false,
            save_text: true,
            save_markdown: true,
            save_json: true,
            organize_by_judgment_date: false,
            organize_by_judgment_month: false,
            per_doc_subdir: false,
        }
    }
}

impl StorageConfig {
    /// Return the configured SQLite path or `<output_dir>/crawler.sqlite`.
    pub fn resolved_db_path(&self) -> PathBuf {
        self.db_path
            .clone()
            .unwrap_or_else(|| self.output_dir.join("crawler.sqlite"))
    }
}

/// Main crawler configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CrawlerConfig {
    pub base_url: String,
    pub courts: Vec<String>,
    pub start_year: Option<i32>,
    pub end_year: Option<i32>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub months: Vec<u32>,
    pub query: Option<String>,
    pub max_docs: Option<usize>,
    pub max_pages_per_query: Option<usize>,
    pub workers: usize,
    pub delay_min: f64,
    pub delay_max: f64,
    pub browser: BrowserConfig,
    pub storage: StorageConfig,
    pub resume: bool,
}

impl Default for CrawlerConfig {
    fn default() -> Self {
        Self {
            base_url: "https://indiankanoon.org".to_string(),
            courts: Vec::new(),
            start_year: None,
            end_year: None,
            date_from: None,
            date_to: None,
            months: Vec::new(),
            query: None,
            max_docs: None,
            max_pages_per_query: None,
            workers: 1,
            delay_min: 1.0,
            delay_max: 3.0,
            browser: BrowserConfig::default(),
            storage: StorageConfig::default(),
            resume: true,
        }
    }
}

impl CrawlerConfig {
    /// Validate invariants across year, month, date, delay, worker, and browser config fields.
    pub fn validate(&self) -> Result<()> {
        if self.browser.human_preset != "default" && self.browser.human_preset != "careful" {
            bail!(
                "Invalid human_preset '{}': expected 'default' or 'careful'",
                self.browser.human_preset
            );
        }
        if self.browser.proxy_pool_size == 0 {
            bail!("proxy_pool_size must be >= 1");
        }
        if self.browser.timeout_ms < 1000 {
            bail!("timeout_ms must be >= 1000");
        }
        if self.workers == 0 {
            bail!("workers must be >= 1");
        }
        if let Some(m) = self.max_docs {
            if m == 0 {
                bail!("max_docs must be >= 1");
            }
        }
        if let Some(p) = self.max_pages_per_query {
            if p == 0 {
                bail!("max_pages_per_query must be >= 1");
            }
        }
        if self.delay_min < 0.0 || self.delay_max < 0.0 {
            bail!("delay_min and delay_max must be >= 0.0");
        }
        if self.delay_max < self.delay_min {
            bail!(
                "delay_max ({}) must be >= delay_min ({})",
                self.delay_max,
                self.delay_min
            );
        }
        for &m in &self.months {
            if !(1..=12).contains(&m) {
                bail!("Month values must be between 1 and 12; got {}", m);
            }
        }
        if let Some(y) = self.start_year {
            if !(1800..=2100).contains(&y) {
                bail!("start_year ({}) must be within 1800..=2100", y);
            }
        }
        if let Some(y) = self.end_year {
            if !(1800..=2100).contains(&y) {
                bail!("end_year ({}) must be within 1800..=2100", y);
            }
        }
        if let (Some(sy), Some(ey)) = (self.start_year, self.end_year) {
            if sy > ey {
                bail!("start_year ({}) must be <= end_year ({})", sy, ey);
            }
        }
        let mut parsed_from = None;
        if let Some(ref df) = self.date_from {
            let trimmed = df.trim();
            let d = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
                .map_err(|_| anyhow::anyhow!("Expected date_from in YYYY-MM-DD format, got '{}'", df))?;
            parsed_from = Some(d);
        }
        let mut parsed_to = None;
        if let Some(ref dt) = self.date_to {
            let trimmed = dt.trim();
            let d = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
                .map_err(|_| anyhow::anyhow!("Expected date_to in YYYY-MM-DD format, got '{}'", dt))?;
            parsed_to = Some(d);
        }
        if let (Some(df), Some(dt)) = (parsed_from, parsed_to) {
            if df > dt {
                bail!("date_from ({}) must be <= date_to ({})", df, dt);
            }
        }
        Ok(())
    }
}
