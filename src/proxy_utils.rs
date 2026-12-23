//! Proxy list fetching, parsing, and concurrent validation utilities.

use anyhow::Result;
use rand::seq::SliceRandom;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock,
};
use std::thread;
use std::time::Duration;
use tracing::{debug, info};

pub const DEFAULT_PROXY_LIST_URL: &str =
    "https://raw.githubusercontent.com/iplocate/free-proxy-list/main/all-proxies.txt";
pub const TEST_URL: &str = "https://api.iplocate.io/ip";

/// A normalized proxy candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyCandidate {
    pub raw: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

impl ProxyCandidate {
    pub fn url(&self) -> String {
        format!("{}://{}:{}", self.scheme, self.host, self.port)
    }
}

fn proxy_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(https?|socks4|socks5)://([^:/\s]+):(\d+)$").expect("valid proxy regex")
    })
}

/// Parse a proxy string in `scheme://host:port` format.
pub fn parse_proxy(proxy: &str) -> Option<ProxyCandidate> {
    let trimmed = proxy.trim();
    let caps = proxy_re().captures(trimmed)?;
    let port: u16 = caps.get(3)?.as_str().parse().ok()?;
    Some(ProxyCandidate {
        raw: trimmed.to_string(),
        scheme: caps.get(1)?.as_str().to_lowercase(),
        host: caps.get(2)?.as_str().to_string(),
        port,
    })
}

/// Mask credentials inside a proxy URL for safe logging.
pub fn mask_proxy_url(proxy: &str) -> String {
    static MASK_RE: OnceLock<Regex> = OnceLock::new();
    let re = MASK_RE.get_or_init(|| Regex::new(r"://([^:@]+):([^@]+)@").expect("valid mask regex"));
    re.replace(proxy, "://***:***@").to_string()
}

/// Fetch a raw newline-delimited proxy list URL.
pub fn fetch_proxy_list(url: &str, timeout_secs: f64) -> Result<Vec<String>> {
    info!("Fetching proxy list from {}", url);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs_f64(timeout_secs.max(1.0)))
        .build()?;
    let body = client.get(url).send()?.error_for_status()?.text()?;
    let proxies = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(ToString::to_string)
        .collect();
    Ok(proxies)
}

/// Validate a proxy candidate by checking reachability against [`TEST_URL`].
pub fn validate_proxy(proxy: &str, timeout_secs: f64) -> bool {
    let Some(parsed) = parse_proxy(proxy) else {
        return false;
    };
    let Ok(proxy_cfg) = reqwest::Proxy::all(parsed.url()) else {
        return false;
    };
    let Ok(client) = reqwest::blocking::Client::builder()
        .proxy(proxy_cfg)
        .timeout(Duration::from_secs_f64(timeout_secs.max(1.0)))
        .build()
    else {
        return false;
    };

    match client.get(TEST_URL).send() {
        Ok(resp) => {
            if !resp.status().is_success() {
                return false;
            }
            resp.text().map(|t| !t.trim().is_empty()).unwrap_or(false)
        }
        Err(e) => {
            debug!("Proxy validation failed for {}: {}", proxy, e);
            false
        }
    }
}

/// Fetch proxy candidates and validate them concurrently using worker threads.
pub fn fetch_and_validate_proxies(
    url: &str,
    limit: Option<usize>,
    shuffle: bool,
    timeout_secs: f64,
    max_workers: usize,
    first_valid_only: bool,
) -> Result<Vec<String>> {
    let raw = fetch_proxy_list(url, 20.0)?;
    let mut candidates: Vec<ProxyCandidate> = raw.into_iter().filter_map(|p| parse_proxy(&p)).collect();
    if shuffle {
        let mut rng = rand::thread_rng();
        candidates.shuffle(&mut rng);
    }

    let workers = max_workers.max(1).min(candidates.len().max(1));
    let target_limit = if first_valid_only {
        1
    } else {
        limit.unwrap_or(candidates.len())
    };
    if candidates.is_empty() || target_limit == 0 {
        return Ok(Vec::new());
    }

    let queue = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(candidates)));
    let results = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let done = Arc::new(AtomicBool::new(false));

    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let q = Arc::clone(&queue);
        let r = Arc::clone(&results);
        let d = Arc::clone(&done);
        handles.push(thread::spawn(move || {
            while !d.load(Ordering::Relaxed) {
                let next = {
                    let mut guard = q.lock().unwrap_or_else(|e| e.into_inner());
                    guard.pop_front()
                };
                let Some(cand) = next else {
                    break;
                };
                let url = cand.url();
                if validate_proxy(&url, timeout_secs) {
                    let mut guard = r.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.len() < target_limit {
                        guard.push(url);
                    }
                    if guard.len() >= target_limit {
                        d.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }

    let validated = results.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Ok(validated)
}

/// Choose a random proxy from a slice.
pub fn choose_proxy(proxies: &[String]) -> Option<String> {
    let valid: Vec<&String> = proxies.iter().filter(|p| !p.trim().is_empty()).collect();
    let mut rng = rand::thread_rng();
    valid.choose(&mut rng).map(|s| (*s).clone())
}
