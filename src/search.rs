//! Indian Kanoon search results parser and URL builder.

use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use url::form_urlencoded;

/// A single search result item extracted from `/search/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub cites_count: usize,
    pub cited_by_count: usize,
    pub headline: Option<String>,
    pub url: String,
}

fn doc_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/(?:doc|docfragment)/(\d+)/").expect("valid doc_id regex"))
}

fn full_doc_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/doc/(\d+)/").expect("valid full doc regex"))
}

fn cites_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)cites\s*(\d+)").expect("valid cites regex"))
}

fn cited_by_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)cited\s*by\s*(\d+)").expect("valid cited_by regex"))
}

/// Builds paginated search URLs and parses search HTML.
pub struct SearchScraper {
    pub base_url: String,
}

impl Default for SearchScraper {
    fn default() -> Self {
        Self::new("https://indiankanoon.org")
    }
}

impl SearchScraper {
    pub fn new(base_url: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    /// Construct a properly encoded paginated Indian Kanoon search URL.
    pub fn build_search_url(&self, query: &str, page_num: usize) -> String {
        let encoded: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
        if page_num > 0 {
            format!("{}/search/?formInput={}&pagenum={}", self.base_url, encoded, page_num)
        } else {
            format!("{}/search/?formInput={}", self.base_url, encoded)
        }
    }

    /// Extract all [`SearchResultItem`] entries from raw search page HTML.
    pub fn parse_search_html(&self, html_content: &str) -> Vec<SearchResultItem> {
        let doc = Html::parse_document(html_content);
        let article_sel = Selector::parse("article.result").expect("valid selector");
        let div_sel = Selector::parse("div.result").expect("valid selector");
        let title_sel = Selector::parse("h4.result_title, div.result_title").expect("valid selector");
        let a_sel = Selector::parse("a").expect("valid selector");
        let docsource_sel = Selector::parse("span.docsource, div.docsource").expect("valid selector");
        let cite_tag_sel = Selector::parse("a.cite_tag").expect("valid selector");
        let headline_sel = Selector::parse("div.headline").expect("valid selector");

        let mut articles: Vec<_> = doc.select(&article_sel).collect();
        if articles.is_empty() {
            articles = doc.select(&div_sel).collect();
        }

        let mut items = Vec::new();
        for article in articles {
            let Some(title_tag) = article.select(&title_sel).next() else {
                continue;
            };
            let Some(link) = title_tag.select(&a_sel).next() else {
                continue;
            };
            let Some(href) = link.value().attr("href").map(str::trim) else {
                continue;
            };
            let title = link.text().collect::<String>().trim().to_string();

            let mut doc_id = doc_id_re()
                .captures(href)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string());

            if doc_id.is_none() {
                for a in article.select(&a_sel) {
                    if let Some(h) = a.value().attr("href") {
                        if let Some(caps) = full_doc_re().captures(h) {
                            doc_id = caps.get(1).map(|m| m.as_str().to_string());
                            break;
                        }
                    }
                }
            }

            let Some(doc_id) = doc_id else {
                continue;
            };

            let court = article
                .select(&docsource_sel)
                .next()
                .map(|el| el.text().collect::<String>().trim().to_string())
                .filter(|s| !s.is_empty());

            let mut cites_count = 0usize;
            let mut cited_by_count = 0usize;
            for tag in article.select(&cite_tag_sel) {
                let text = tag.text().collect::<String>().to_lowercase();
                if let Some(c) = cites_re()
                    .captures(&text)
                    .and_then(|caps| caps.get(1))
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                {
                    cites_count = c;
                }
                if let Some(cb) = cited_by_re()
                    .captures(&text)
                    .and_then(|caps| caps.get(1))
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                {
                    cited_by_count = cb;
                }
            }

            let headline = article
                .select(&headline_sel)
                .next()
                .map(|el| el.text().collect::<String>().trim().to_string())
                .filter(|s| !s.is_empty());

            items.push(SearchResultItem {
                url: format!("{}/doc/{}/", self.base_url, doc_id),
                doc_id,
                title,
                court,
                cites_count,
                cited_by_count,
                headline,
            });
        }

        items
    }
}
