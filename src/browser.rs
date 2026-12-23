//! CDP browser manager backed by `headless_chrome`.
//!
//! Auto-discovers a locally cached CloakBrowser binary (if present) or system Chrome/Chromium.
//! Strictly refuses to bypass or wait out CAPTCHAs or anti-bot challenges; returns
//! [`BrowserError::ChallengeBlocked`] immediately upon detection.

use crate::config::BrowserConfig;
use crate::proxy_utils::{
    choose_proxy, fetch_and_validate_proxies, fetch_proxy_list, mask_proxy_url, validate_proxy,
};
use headless_chrome::{types::PrintToPdfOptions, Browser, LaunchOptionsBuilder};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use thiserror::Error;
use tracing::{debug, info, warn};

/// Errors produced by browser lifecycle and navigation operations.
#[derive(Debug, Error)]
pub enum BrowserError {
    #[error("No Chrome/Chromium or cached CloakBrowser binary found on this system. Set IK_BROWSER_BINARY or install Chrome/Chromium.")]
    NotInstalled,

    #[error("Anti-bot or CAPTCHA challenge detected at {0}. Automatic bypass is disabled; stopping navigation.")]
    ChallengeBlocked(String),

    #[error("HTTP status {0} returned for {1}")]
    HttpStatus(u16, String),

    #[error("Failed to navigate to {0}")]
    NavigationFailed(String),
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedProxy {
    proxy: String,
}

/// Manages a lazily-started CDP Chromium browser instance.
pub struct BrowserManager {
    pub config: BrowserConfig,
    browser: Option<Browser>,
    pub active_proxy: Option<String>,
    pub proxy_blocked: bool,
}

impl BrowserManager {
    pub fn new(config: BrowserConfig) -> Self {
        Self {
            config,
            browser: None,
            active_proxy: None,
            proxy_blocked: false,
        }
    }

    /// Check whether page HTML contains a Cloudflare, Turnstile, or CAPTCHA challenge.
    pub fn is_challenge_html(html: &str) -> bool {
        let lower = html.to_lowercase();
        lower.contains("just a moment...")
            || lower.contains("cf-chl-widget")
            || lower.contains("turnstile")
            || lower.contains("g-recaptcha")
            || lower.contains("hcaptcha")
    }

    /// Verify a file exists, exceeds 100 bytes, and begins with `%PDF-`.
    pub fn is_valid_pdf(path: &Path) -> bool {
        let Ok(meta) = fs::metadata(path) else {
            return false;
        };
        if meta.len() <= 100 {
            return false;
        }
        let Ok(bytes) = fs::read(path) else {
            return false;
        };
        bytes.starts_with(b"%PDF-")
    }

    /// Discover a usable Chromium executable path and flavor label.
    pub fn discover_browser_binary(configured: Option<&Path>) -> Option<(PathBuf, &'static str)> {
        if let Some(p) = configured {
            if p.is_file() {
                return Some((p.to_path_buf(), "configured"));
            }
        }
        if let Ok(env_bin) = std::env::var("IK_BROWSER_BINARY") {
            let p = PathBuf::from(env_bin);
            if p.is_file() {
                return Some((p, "env:IK_BROWSER_BINARY"));
            }
        }

        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let cloak_dirs = [
                home.join(".cache").join("cloakbrowser"),
                home.join("Library").join("Caches").join("cloakbrowser"),
                PathBuf::from(".cloakbrowser"),
            ];
            for dir in &cloak_dirs {
                if let Some(found) = find_binary_in_dir(dir, 4) {
                    return Some((found, "cloakbrowser-cache"));
                }
            }
        }

        for candidate in [
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ] {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return Some((p, "system-chromium"));
            }
        }

        None
    }

    /// Diagnostic JSON about the Rust CDP browser engine and discovered binary.
    pub fn get_stealth_info(configured: Option<&Path>) -> serde_json::Value {
        let discovered = Self::discover_browser_binary(configured);
        let (installed, flavor, binary_path) = match discovered {
            Some((path, fl)) => (true, fl.to_string(), Some(path.display().to_string())),
            None => (false, "none".to_string(), None),
        };

        json!({
            "engine": "headless_chrome (CDP)",
            "engine_version": env!("CARGO_PKG_VERSION"),
            "binary_installed": installed,
            "binary_tier_or_flavor": flavor,
            "binary_path": binary_path,
            "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            "challenge_policy": "fail-fast (never bypasses CAPTCHA or Turnstile)",
        })
    }

    /// Lazily launch the CDP Chromium instance if it is not already running.
    pub fn ensure_started(&mut self) -> Result<&Browser, BrowserError> {
        #[allow(clippy::unnecessary_unwrap)]
        if self.browser.is_some() {
            return Ok(self.browser.as_ref().expect("checked is_some"));
        }

        let (binary_path, flavor) = Self::discover_browser_binary(self.config.browser_binary.as_deref())
            .ok_or(BrowserError::NotInstalled)?;

        let mut proxy_to_use = self.config.proxy.clone();
        if proxy_to_use.is_none() && self.config.proxy_source_url.is_some() {
            if let Some(cached) = self.load_cached_proxy() {
                info!("Using cached proxy from previous run.");
                proxy_to_use = Some(cached);
            }
        }

        let display_proxy = proxy_to_use
            .as_deref()
            .map(mask_proxy_url)
            .unwrap_or_else(|| "None".to_string());

        info!(
            "Launching CDP browser ({}, path={}, headless={}, proxy={})...",
            flavor,
            binary_path.display(),
            self.config.headless,
            display_proxy
        );

        let mut builder = LaunchOptionsBuilder::default();
        builder
            .headless(self.config.headless)
            .path(Some(binary_path))
            .window_size(Some((1280, 800)))
            .idle_browser_timeout(Duration::from_secs(120));

        if let Some(ref p) = proxy_to_use {
            builder.proxy_server(Some(p.as_str()));
            self.active_proxy = Some(p.clone());
        }

        let mut args: Vec<&OsStr> = Vec::new();
        let mut owned_args: Vec<String> = Vec::new();
        owned_args.push("--no-sandbox".to_string());
        owned_args.push("--disable-dev-shm-usage".to_string());
        if let Some(ref lang) = self.config.locale {
            owned_args.push(format!("--lang={}", lang));
        }
        if let Some(ref dir) = self.config.persistent_profile_dir {
            owned_args.push(format!("--user-data-dir={}", dir));
        }
        for extra in &self.config.extra_args {
            owned_args.push(extra.clone());
        }
        for a in &owned_args {
            args.push(OsStr::new(a));
        }
        builder.args(args);

        let options = builder
            .build()
            .map_err(|e| BrowserError::NavigationFailed(format!("LaunchOptions error: {}", e)))?;

        let browser = Browser::new(options)
            .map_err(|e| BrowserError::NavigationFailed(format!("Browser launch error: {}", e)))?;

        if self.config.proxy_source_url.is_some() && self.config.proxy_background_refresh {
            self.start_background_proxy_refresh();
        }

        self.browser = Some(browser);
        Ok(self.browser.as_ref().expect("just inserted"))
    }

    /// Close the active browser handle.
    pub fn close(&mut self) {
        self.browser = None;
    }

    /// Restart browser without any proxy configured.
    pub fn restart_without_proxy(&mut self) -> Result<(), BrowserError> {
        warn!("Restarting browser without proxy after block/stale proxy detection.");
        self.close();
        self.config.proxy = None;
        self.config.proxy_source_url = None;
        self.config.proxy_validate = false;
        self.config.proxy_background_refresh = false;
        self.active_proxy = None;
        self.proxy_blocked = false;
        self.ensure_started()?;
        Ok(())
    }

    /// Navigate to `url` and return rendered HTML, failing fast on CAPTCHA/Turnstile challenges.
    pub fn fetch_page_html(&mut self, url: &str, max_retries: usize) -> Result<String, BrowserError> {
        let attempts = max_retries.max(1);
        for attempt in 1..=attempts {
            debug!("Navigating to {} (attempt {}/{})", url, attempt, attempts);
            let browser = self.ensure_started()?;
            let tab = match browser.new_tab() {
                Ok(t) => t,
                Err(e) => {
                    warn!("Failed opening CDP tab for {}: {} (attempt {})", url, e, attempt);
                    thread::sleep(Duration::from_secs((2 * attempt) as u64));
                    continue;
                }
            };
            tab.set_default_timeout(Duration::from_millis(self.config.timeout_ms));

            if let Err(e) = tab.navigate_to(url) {
                warn!("Navigation error for {}: {} (attempt {})", url, e, attempt);
                let _ = tab.close(false);
                thread::sleep(Duration::from_secs((2 * attempt) as u64));
                continue;
            }
            if let Err(e) = tab.wait_until_navigated() {
                warn!("Wait navigation error for {}: {} (attempt {})", url, e, attempt);
                let _ = tab.close(false);
                thread::sleep(Duration::from_secs((2 * attempt) as u64));
                continue;
            }

            let html = match tab.get_content() {
                Ok(c) => c,
                Err(e) => {
                    warn!("Content read error for {}: {} (attempt {})", url, e, attempt);
                    let _ = tab.close(false);
                    thread::sleep(Duration::from_secs((2 * attempt) as u64));
                    continue;
                }
            };
            let _ = tab.close(false);

            if Self::is_challenge_html(&html) {
                warn!(
                    "Detected anti-bot/CAPTCHA challenge at {}. Failing fast without bypass.",
                    url
                );
                if self.active_proxy.is_some() {
                    self.proxy_blocked = true;
                    self.save_cached_proxy("");
                }
                return Err(BrowserError::ChallengeBlocked(url.to_string()));
            }

            return Ok(html);
        }

        Err(BrowserError::NavigationFailed(url.to_string()))
    }

    /// Download a PDF directly if a PDF link exists, otherwise render via CDP `print_to_pdf`.
    pub fn render_or_download_pdf(
        &mut self,
        doc_url: &str,
        html: &str,
        target_path: &Path,
    ) -> Result<bool, BrowserError> {
        if let Some(parent) = target_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Method 1: Check for direct PDF href inside HTML
        if let Some(pdf_url) = extract_direct_pdf_url(doc_url, html) {
            if let Ok(bytes) = self.fetch_bytes_with_reqwest(&pdf_url) {
                if fs::write(target_path, &bytes).is_ok() && Self::is_valid_pdf(target_path) {
                    info!("Saved direct PDF to {} ({} bytes)", target_path.display(), bytes.len());
                    return Ok(true);
                }
                let _ = fs::remove_file(target_path);
            }
        }

        // Method 2: Render page via CDP print_to_pdf
        let browser = self.ensure_started()?;
        let tab = browser
            .new_tab()
            .map_err(|e| BrowserError::NavigationFailed(format!("Tab error: {}", e)))?;
        tab.set_default_timeout(Duration::from_millis(self.config.timeout_ms));
        tab.navigate_to(doc_url)
            .and_then(|_| tab.wait_until_navigated())
            .map_err(|e| {
                let _ = tab.close(false);
                BrowserError::NavigationFailed(format!("PDF navigation error: {}", e))
            })?;

        let check_html = tab.get_content().unwrap_or_default();
        if Self::is_challenge_html(&check_html) {
            let _ = tab.close(false);
            return Err(BrowserError::ChallengeBlocked(doc_url.to_string()));
        }

        let pdf_opts = PrintToPdfOptions {
            print_background: Some(true),
            paper_width: Some(8.27),
            paper_height: Some(11.69),
            margin_top: Some(0.79),
            margin_bottom: Some(0.79),
            margin_left: Some(0.59),
            margin_right: Some(0.59),
            ..Default::default()
        };

        let pdf_res = tab.print_to_pdf(Some(pdf_opts));
        let _ = tab.close(false);

        match pdf_res {
            Ok(bytes) => {
                if fs::write(target_path, &bytes).is_ok() && Self::is_valid_pdf(target_path) {
                    info!("Saved rendered PDF to {}", target_path.display());
                    return Ok(true);
                }
                let _ = fs::remove_file(target_path);
                Ok(false)
            }
            Err(e) => {
                warn!("Failed to render PDF for {}: {}", doc_url, e);
                Ok(false)
            }
        }
    }

    fn fetch_bytes_with_reqwest(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        let mut builder = reqwest::blocking::Client::builder()
            .timeout(Duration::from_millis(self.config.timeout_ms.max(5000)));
        if let Some(ref p) = self.active_proxy {
            builder = builder.proxy(reqwest::Proxy::all(p)?);
        }
        let client = builder.build()?;
        let resp = client.get(url).send()?.error_for_status()?;
        Ok(resp.bytes()?.to_vec())
    }

    /// Randomized human-paced pause between requests.
    pub fn sleep_random(delay_min: f64, delay_max: f64) {
        let lo = delay_min.max(0.0);
        let hi = delay_max.max(lo);
        if hi <= 0.0 {
            return;
        }
        let dur = if (hi - lo).abs() < f64::EPSILON {
            lo
        } else {
            rand::thread_rng().gen_range(lo..=hi)
        };
        thread::sleep(Duration::from_secs_f64(dur));
    }

    /// Access the shared `Arc`-like browser reference safely by returning clone if started.
    pub fn is_started(&self) -> bool {
        self.browser.is_some()
    }

    /// Helper used internally to clear or save a cached proxy entry.
    fn load_cached_proxy(&self) -> Option<String> {
        let path = self.config.proxy_cache_path.as_ref()?;
        let text = fs::read_to_string(path).ok()?;
        let parsed: CachedProxy = serde_json::from_str(&text).ok()?;
        if parsed.proxy.trim().is_empty() {
            None
        } else {
            Some(parsed.proxy)
        }
    }

    fn save_cached_proxy(&self, proxy: &str) {
        let Some(ref path) = self.config.proxy_cache_path else {
            return;
        };
        if proxy.is_empty() {
            let _ = fs::remove_file(path);
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&CachedProxy {
            proxy: proxy.to_string(),
        }) {
            let _ = fs::write(path, json);
        }
    }

    fn start_background_proxy_refresh(&self) {
        let Some(source_url) = self.config.proxy_source_url.clone() else {
            return;
        };
        let cache_path = self.config.proxy_cache_path.clone();
        let validate = self.config.proxy_validate;
        let pool_size = self.config.proxy_pool_size;

        let _ = Arc::new(());
        thread::spawn(move || {
            let chosen = if validate {
                fetch_and_validate_proxies(
                    &source_url,
                    Some(1),
                    true,
                    3.0,
                    pool_size.clamp(1, 8),
                    true,
                )
                .ok()
                .and_then(|list| choose_proxy(&list))
            } else {
                fetch_proxy_list(&source_url, 20.0).ok().and_then(|list| {
                    list.into_iter()
                        .take(pool_size.max(1))
                        .find(|p| validate_proxy(p, 3.0))
                })
            };

            if let (Some(proxy), Some(path)) = (chosen, cache_path) {
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Ok(json) = serde_json::to_string_pretty(&CachedProxy { proxy }) {
                    let _ = fs::write(path, json);
                    info!("Background proxy refresh complete.");
                }
            }
        });
    }
}

fn find_binary_in_dir(dir: &Path, max_depth: usize) -> Option<PathBuf> {
    if max_depth == 0 || !dir.is_dir() {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if name == "chrome" || name == "chromium" || name == "cloakbrowser" {
                return Some(path);
            }
        } else if path.is_dir() {
            if let Some(found) = find_binary_in_dir(&path, max_depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

fn extract_direct_pdf_url(base_url: &str, html: &str) -> Option<String> {
    let doc = scraper::Html::parse_document(html);
    let sel = scraper::Selector::parse("a[href*='pdf'], form[action*='pdf']").ok()?;
    let base = url::Url::parse(base_url).ok()?;
    for el in doc.select(&sel) {
        if let Some(href) = el.value().attr("href") {
            if href.to_lowercase().contains(".pdf") {
                return base.join(href).ok().map(|u| u.to_string());
            }
        }
    }
    None
}
