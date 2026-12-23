//! Indian Kanoon browse hierarchy explorer (`/browse/` categories, courts, years, and months).

use crate::browser::{BrowserError, BrowserManager};
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use tracing::{error, warn};
use url::Url;

/// Information about a court or tribunal in Indian Kanoon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourtInfo {
    pub court_id: String,
    pub name: String,
    pub category: String,
    pub url: String,
}

/// Information about an indexed year under a court.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearInfo {
    pub court_id: String,
    pub year: i32,
    pub doc_count: usize,
    pub url: String,
}

/// Information about a month-level search query under a court year.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthInfo {
    pub court_id: String,
    pub year: i32,
    pub month_name: String,
    pub search_query: String,
    pub search_url: String,
}

fn court_href_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^/browse/([a-zA-Z0-9_-]+)/?$").expect("valid court href regex"))
}

fn year_href_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^/browse/[^/]+/(\d{4})/?$").expect("valid year href regex"))
}

fn count_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\((\d+)\)").expect("valid count regex"))
}

/// Explores and parses Indian Kanoon's `/browse/` taxonomy.
pub struct HierarchyExplorer {
    pub base_url: String,
}

impl Default for HierarchyExplorer {
    fn default() -> Self {
        Self::new("https://indiankanoon.org")
    }
}

impl HierarchyExplorer {
    pub fn new(base_url: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    fn join_url(&self, href: &str) -> String {
        let base = format!("{}/", self.base_url);
        Url::parse(&base)
            .and_then(|u| u.join(href))
            .map(|u| u.to_string())
            .unwrap_or_else(|_| format!("{}{}", self.base_url, href))
    }

    /// Parse `/browse/` HTML into [`CourtInfo`] records.
    pub fn parse_courts_html(&self, html_content: &str) -> Vec<CourtInfo> {
        let doc = Html::parse_document(html_content);
        let table_sel = Selector::parse("table.browsecat").expect("valid selector");
        let tr_sel = Selector::parse("tr").expect("valid selector");
        let td_sel = Selector::parse("td").expect("valid selector");
        let a_sel = Selector::parse("a").expect("valid selector");

        let Some(table) = doc.select(&table_sel).next() else {
            warn!("Could not find table.browsecat on /browse/");
            return Vec::new();
        };

        let mut courts = Vec::new();
        let mut current_category = "General".to_string();

        for tr in table.select(&tr_sel) {
            let classes: Vec<&str> = tr.value().classes().collect();
            if classes.contains(&"cathead") {
                let text = tr.text().collect::<String>().trim().to_string();
                if !text.is_empty() {
                    current_category = text;
                }
                continue;
            }

            for td in tr.select(&td_sel) {
                for link in td.select(&a_sel) {
                    let Some(href) = link.value().attr("href").map(str::trim) else {
                        continue;
                    };
                    let Some(caps) = court_href_re().captures(href) else {
                        continue;
                    };
                    let court_id = caps.get(1).expect("group 1").as_str().to_string();
                    let name = link.text().collect::<String>().trim().to_string();
                    courts.push(CourtInfo {
                        court_id,
                        name,
                        category: current_category.clone(),
                        url: self.join_url(href),
                    });
                }
            }
        }

        courts
    }

    /// Parse `/browse/<court_id>/` HTML into sorted [`YearInfo`] records.
    pub fn parse_court_years_html(&self, court_id: &str, html_content: &str) -> Vec<YearInfo> {
        let doc = Html::parse_document(html_content);
        let div_sel = Selector::parse("div.browselist").expect("valid selector");
        let a_sel = Selector::parse("a").expect("valid selector");

        let mut years = Vec::new();
        for div in doc.select(&div_sel) {
            let Some(link) = div.select(&a_sel).next() else {
                continue;
            };
            let Some(href) = link.value().attr("href").map(str::trim) else {
                continue;
            };
            let Some(caps) = year_href_re().captures(href) else {
                continue;
            };
            let Ok(year_num) = caps.get(1).expect("group 1").as_str().parse::<i32>() else {
                continue;
            };
            let text = div.text().collect::<String>();
            let doc_count = count_re()
                .captures(&text)
                .and_then(|c| c.get(1))
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(0);

            years.push(YearInfo {
                court_id: court_id.to_string(),
                year: year_num,
                doc_count,
                url: self.join_url(href),
            });
        }

        years.sort_by_key(|y| y.year);
        years
    }

    /// Parse `/browse/<court_id>/<year>/` HTML into decoded [`MonthInfo`] records
    /// without double-encoding query parameters such as `%3A`.
    pub fn parse_year_months_html(&self, court_id: &str, year: i32, html_content: &str) -> Vec<MonthInfo> {
        let doc = Html::parse_document(html_content);
        let div_sel = Selector::parse("div.browselist").expect("valid selector");
        let a_sel = Selector::parse("a").expect("valid selector");

        let mut months = Vec::new();
        for div in doc.select(&div_sel) {
            let Some(link) = div.select(&a_sel).next() else {
                continue;
            };
            let Some(href) = link.value().attr("href").map(str::trim) else {
                continue;
            };
            let month_name = link.text().collect::<String>().trim().to_string();
            let search_url = self.join_url(href);

            let search_query = Url::parse(&search_url)
                .ok()
                .and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "formInput")
                        .map(|(_, v)| v.trim().to_string())
                })
                .unwrap_or_default();

            months.push(MonthInfo {
                court_id: court_id.to_string(),
                year,
                month_name,
                search_query,
                search_url,
            });
        }

        months
    }

    /// Fetch and parse all courts from live `/browse/`.
    pub fn get_all_courts(&self, browser: &mut BrowserManager) -> Result<Vec<CourtInfo>, BrowserError> {
        let url = format!("{}/browse/", self.base_url);
        let html = browser.fetch_page_html(&url, 3)?;
        Ok(self.parse_courts_html(&html))
    }

    /// Fetch and parse available years for a court from live `/browse/<court_id>/`.
    pub fn get_court_years(
        &self,
        browser: &mut BrowserManager,
        court_id: &str,
    ) -> Result<Vec<YearInfo>, BrowserError> {
        let url = format!("{}/browse/{}/", self.base_url, court_id);
        let html = browser.fetch_page_html(&url, 3)?;
        Ok(self.parse_court_years_html(court_id, &html))
    }

    /// Fetch and parse month queries for a court/year from live `/browse/<court_id>/<year>/`.
    pub fn get_year_months(
        &self,
        browser: &mut BrowserManager,
        court_id: &str,
        year: i32,
    ) -> Result<Vec<MonthInfo>, BrowserError> {
        let url = format!("{}/browse/{}/{}/", self.base_url, court_id, year);
        match browser.fetch_page_html(&url, 3) {
            Ok(html) => Ok(self.parse_year_months_html(court_id, year, &html)),
            Err(e) => {
                error!("Failed loading {}: {}", url, e);
                Err(e)
            }
        }
    }
}
