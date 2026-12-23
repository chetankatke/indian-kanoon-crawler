//! Document parser for Indian Kanoon judgment HTML and plain-text reprocessing.

use crate::browser::{BrowserError, BrowserManager};
use crate::utils::normalize_judgment_date_iso;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use url::Url;

/// Information about a case precedent cited or analyzed inside a judgment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PrecedentItem {
    pub case_name: Option<String>,
    pub citation: Option<String>,
    pub doc_id: Option<String>,
    pub url: Option<String>,
    pub treatment: Option<String>,
    pub context: Option<String>,
}

/// Submissions or arguments attributed to counsel or a party.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgumentItem {
    pub party_or_counsel: String,
    pub arguments: String,
}

/// Structured representation of an Indian Kanoon judgment document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DocumentData {
    pub doc_id: String,
    pub url: String,
    pub title: String,
    pub court: Option<String>,
    pub case_type: Option<String>,
    pub case_number: Option<String>,
    pub parties: Option<String>,
    pub bench: Option<String>,
    pub citations: Option<String>,
    pub judgment_date: Option<String>,
    pub judgment_date_iso: Option<String>,
    pub cites_count: usize,
    pub cited_by_count: usize,
    #[serde(default)]
    pub acts: Vec<String>,
    #[serde(default)]
    pub sections: Vec<String>,
    pub outcome: Option<String>,
    pub conclusion: Option<String>,
    pub operative_order: Option<String>,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default)]
    pub precedents_analyzed: Vec<PrecedentItem>,
    #[serde(default)]
    pub arguments: Vec<ArgumentItem>,
    #[serde(default)]
    pub advocates: Vec<String>,
    #[serde(default)]
    pub connected_cases: Vec<String>,
    pub clean_text: String,
    pub markdown_text: String,
    pub raw_html: Option<String>,
    #[serde(default)]
    pub cited_doc_ids: Vec<String>,
    #[serde(default)]
    pub cited_urls: Vec<String>,
    #[serde(default)]
    pub pdf_downloaded: bool,
    pub pdf_filename: Option<String>,
}

/// Parses Indian Kanoon HTML judgment pages into [`DocumentData`].
pub struct DocumentParser {
    pub base_url: String,
}

impl Default for DocumentParser {
    fn default() -> Self {
        Self::new("https://indiankanoon.org")
    }
}

impl DocumentParser {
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

    /// Parse raw HTML string directly into structured [`DocumentData`].
    pub fn parse_html_content(
        &self,
        doc_id: &str,
        html_content: &str,
        save_raw_html: bool,
    ) -> DocumentData {
        let doc_url = format!("{}/doc/{}/", self.base_url, doc_id);
        let soup = Html::parse_document(html_content);

        let title = extract_title(&soup, doc_id);

        static DATE_RE: OnceLock<Regex> = OnceLock::new();
        let date_re = DATE_RE.get_or_init(|| {
            Regex::new(r"on\s+(\d{1,2}(?:st|nd|rd|th)?\s+[A-Za-z]+,?\s+\d{4})").expect("valid date regex")
        });
        let judgment_date = date_re
            .captures(&title)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());

        let court = extract_court(&soup);
        let (case_type, case_number) = extract_case_type_number(&title);
        let parties = extract_parties(&title);

        let full_text = element_text_joined(soup.root_element(), " ");
        let bench = extract_bench(&soup, &full_text);
        let citations = extract_citations(&soup);
        let (cites_count, cited_by_count) = extract_cite_counts(&soup);

        let container_sel =
            Selector::parse("div.judgments, article.middle_column, main").expect("valid selector");
        let target_container = soup
            .select(&container_sel)
            .next()
            .unwrap_or_else(|| soup.root_element());

        let (clean_text, markdown_text) = extract_judgment_text(target_container);
        let (cited_doc_ids, cited_urls) = extract_cited_links(&soup);

        let act_source = format!("{} {} {}", title, full_text, clean_text);
        let (acts, sections) = extract_acts_and_sections(&act_source);

        let blockquotes = extract_blockquotes(&soup);
        let outcome_source = format!("{} {}", full_text, clean_text).to_lowercase();
        let (outcome, conclusion, operative_order) =
            extract_conclusion_and_operative_order(&outcome_source, &blockquotes, &clean_text);

        let issues = extract_issues(&clean_text);
        let precedents_analyzed = self.extract_precedent_analysis(&soup, &clean_text);
        let arguments = extract_arguments(&clean_text);
        let advocates = extract_advocates(&soup);
        let connected_cases = extract_connected_cases(&clean_text);
        let judgment_date_iso = normalize_judgment_date_iso(judgment_date.as_deref());

        let raw_html = if save_raw_html {
            Some(build_clean_html(
                &title,
                court.as_deref(),
                bench.as_deref(),
                citations.as_deref(),
                judgment_date.as_deref(),
                &clean_text,
                &issues,
                conclusion.as_deref(),
                operative_order.as_deref(),
                &precedents_analyzed,
                &arguments,
                &advocates,
                &connected_cases,
            ))
        } else {
            None
        };

        DocumentData {
            doc_id: doc_id.to_string(),
            url: doc_url,
            title,
            court,
            case_type,
            case_number,
            parties,
            bench,
            citations,
            judgment_date,
            judgment_date_iso,
            cites_count,
            cited_by_count,
            acts,
            sections,
            outcome,
            conclusion,
            operative_order,
            issues,
            precedents_analyzed,
            arguments,
            advocates,
            connected_cases,
            clean_text,
            markdown_text,
            raw_html,
            cited_doc_ids,
            cited_urls,
            pdf_downloaded: false,
            pdf_filename: None,
        }
    }

    /// Re-extract structured metadata (acts, sections, issues, outcomes, operative orders,
    /// precedents, arguments, connected cases, and ISO date) purely from an existing
    /// [`DocumentData`] record when raw HTML is unavailable.
    pub fn reparse_text_metadata(&self, existing: &DocumentData) -> DocumentData {
        let mut updated = existing.clone();
        let source = format!("{} {}", updated.title, updated.clean_text);
        let (acts, sections) = extract_acts_and_sections(&source);
        if !acts.is_empty() {
            updated.acts = acts;
        }
        if !sections.is_empty() {
            updated.sections = sections;
        }
        let outcome_src = source.to_lowercase();
        let (outcome, conclusion, operative_order) =
            extract_conclusion_and_operative_order(&outcome_src, &[], &updated.clean_text);
        if outcome.is_some() {
            updated.outcome = outcome;
        }
        if operative_order.is_some() {
            updated.operative_order = operative_order;
        }
        if conclusion.is_some() {
            updated.conclusion = conclusion;
        }
        let issues = extract_issues(&updated.clean_text);
        if !issues.is_empty() {
            updated.issues = issues;
        }
        let text_precedents = extract_text_precedents(&updated.clean_text);
        if !text_precedents.is_empty() {
            let mut merged = updated.precedents_analyzed.clone();
            let mut seen: HashSet<String> = merged
                .iter()
                .filter_map(|p| p.citation.as_ref().map(|c| c.to_lowercase()))
                .collect();
            for p in text_precedents {
                let key = p
                    .citation
                    .as_deref()
                    .or(p.case_name.as_deref())
                    .unwrap_or_default()
                    .to_lowercase();
                if !key.is_empty() && seen.insert(key) {
                    merged.push(p);
                }
            }
            updated.precedents_analyzed = merged;
        }
        let args = extract_arguments(&updated.clean_text);
        if !args.is_empty() {
            updated.arguments = args;
        }
        let connected = extract_connected_cases(&updated.clean_text);
        if !connected.is_empty() {
            updated.connected_cases = connected;
        }
        if updated.judgment_date_iso.is_none() {
            updated.judgment_date_iso = normalize_judgment_date_iso(updated.judgment_date.as_deref());
        }
        updated
    }

    /// Fetch a live `/doc/<doc_id>/` page via [`BrowserManager`], parse it, and optionally save PDF.
    pub fn fetch_and_parse_document(
        &self,
        browser: &mut BrowserManager,
        doc_id: &str,
        download_pdf: bool,
        pdf_save_dir: Option<&Path>,
        save_raw_html: bool,
    ) -> Result<DocumentData, BrowserError> {
        let doc_url = format!("{}/doc/{}/", self.base_url, doc_id);
        let html = browser.fetch_page_html(&doc_url, 3)?;
        let mut doc_data = self.parse_html_content(doc_id, &html, save_raw_html);

        if download_pdf {
            if let Some(dir) = pdf_save_dir {
                let _ = std::fs::create_dir_all(dir);
                let pdf_path = dir.join(format!("{}.pdf", doc_id));
                match browser.render_or_download_pdf(&doc_url, &html, &pdf_path) {
                    Ok(true) => {
                        doc_data.pdf_downloaded = true;
                        doc_data.pdf_filename = Some(format!("{}.pdf", doc_id));
                    }
                    Ok(false) => {}
                    Err(e @ BrowserError::ChallengeBlocked(_)) => return Err(e),
                    Err(_) => {}
                }
            }
        }

        Ok(doc_data)
    }

    fn extract_precedent_analysis(&self, soup: &Html, clean_text: &str) -> Vec<PrecedentItem> {
        let mut precedents: Vec<PrecedentItem> = Vec::new();
        let mut name_to_idx: HashMap<String, usize> = HashMap::new();
        let mut cite_to_idx: HashMap<String, usize> = HashMap::new();

        static DOC_LINK_RE: OnceLock<Regex> = OnceLock::new();
        let doc_link_re =
            DOC_LINK_RE.get_or_init(|| Regex::new(r"/doc(?:fragment)?/(\d+)/").expect("valid link regex"));

        let a_sel = Selector::parse("a[href]").expect("valid selector");
        for a in soup.select(&a_sel) {
            let Some(href) = a.value().attr("href").map(str::trim) else {
                continue;
            };
            let Some(caps) = doc_link_re.captures(href) else {
                continue;
            };
            let doc_id = caps.get(1).expect("group 1").as_str().to_string();
            let raw_text = element_text_joined(a, " ");
            let Some(case_name) = clean_case_name(Some(&raw_text)) else {
                continue;
            };
            if case_name.len() <= 3 {
                continue;
            }
            let parent_text = a
                .parent()
                .and_then(ElementRef::wrap)
                .map(|p| element_text_joined(p, " "))
                .unwrap_or_default();
            let treatment = detect_precedent_treatment(&parent_text).to_string();
            let context = if parent_text.is_empty() {
                None
            } else {
                Some(truncate_chars(&parent_text, 300))
            };
            let idx = precedents.len();
            name_to_idx.insert(case_name.to_lowercase(), idx);
            precedents.push(PrecedentItem {
                case_name: Some(case_name),
                citation: None,
                doc_id: Some(doc_id),
                url: Some(self.join_url(href)),
                treatment: Some(treatment),
                context,
            });
        }

        for item in extract_text_precedents(clean_text) {
            if let Some(ref cname) = item.case_name {
                let key = cname.to_lowercase();
                if let Some(&idx) = name_to_idx.get(&key) {
                    if precedents[idx].citation.is_none() {
                        precedents[idx].citation = item.citation.clone();
                    }
                    if let Some(ref c) = item.citation {
                        cite_to_idx.insert(c.to_lowercase(), idx);
                    }
                    // Upgrade treatment if the text window provides a more specific signal
                    if precedents[idx].treatment.as_deref() == Some("cited") {
                        if let Some(ref t) = item.treatment {
                            if t != "cited" {
                                precedents[idx].treatment = Some(t.clone());
                            }
                        }
                    }
                    continue;
                }
            }
            if let Some(ref cite) = item.citation {
                if cite_to_idx.contains_key(&cite.to_lowercase()) {
                    continue;
                }
            }
            let idx = precedents.len();
            if let Some(ref cname) = item.case_name {
                name_to_idx.insert(cname.to_lowercase(), idx);
            }
            if let Some(ref cite) = item.citation {
                cite_to_idx.insert(cite.to_lowercase(), idx);
            }
            precedents.push(item);
        }

        precedents
    }
}

/// Detect how a citing judgment treated a referenced precedent.
pub fn detect_precedent_treatment(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    if lower.contains("overruled") || lower.contains("no longer good law") || lower.contains("set aside") {
        "overruled"
    } else if lower.contains("doubted") || lower.contains("per incuriam") {
        "doubted"
    } else if lower.contains("distinguished") || lower.contains("distinguishable") {
        "distinguished"
    } else if lower.contains("relied upon")
        || lower.contains("relying on")
        || lower.contains("followed")
        || lower.contains("applied")
    {
        "relied upon"
    } else if lower.contains("referred to") || lower.contains("cited") || lower.contains("in the case of") {
        "referred"
    } else {
        "cited"
    }
}

fn extract_text_precedents(clean_text: &str) -> Vec<PrecedentItem> {
    let mut results = Vec::new();
    let mut cite_seen = HashSet::new();

    static CASE_CITE_RE: OnceLock<Regex> = OnceLock::new();
    let case_cite_re = CASE_CITE_RE.get_or_init(|| {
        Regex::new(
            r"([A-Z][A-Za-z0-9\s,\.\-&]{3,80}?\s+v(?:s)?\.?\s+[A-Z][A-Za-z0-9\s,\.\-&]{3,80}?)\s*[,\[\(]?\s*(\(?\d{4}\)?\s*(?:\(\d+\)|\d+)?\s*(?:SCC|SCR|AIR|Bom\s*CR|DLT|Comp\s*Cas|ILR|SCALE|JT|MLJ|Cri\s*LJ|GLR|Comp\s*LJ)\s*[\(\[]?\d*[\)\]]?\s*\d+)",
        )
        .expect("valid case cite regex")
    });

    for caps in case_cite_re.captures_iter(clean_text) {
        let full = caps.get(0).expect("group 0");
        let case_name = clean_case_name(caps.get(1).map(|m| m.as_str()));
        let raw_cite = norm_cite(caps.get(2).expect("group 2").as_str());
        let ctx = context_window(clean_text, full.start(), full.end(), 100);
        let treatment = detect_precedent_treatment(&ctx).to_string();
        cite_seen.insert(raw_cite.to_lowercase());
        results.push(PrecedentItem {
            case_name,
            citation: Some(raw_cite),
            doc_id: None,
            url: None,
            treatment: Some(treatment),
            context: Some(ctx),
        });
    }

    static STANDALONE_CITE_RE: OnceLock<Regex> = OnceLock::new();
    let standalone_re = STANDALONE_CITE_RE.get_or_init(|| {
        Regex::new(
            r"(\(?\d{4}\)?\s+(?:\(\d+\)|\d+)?\s*(?:SCC|SCR|AIR\s+[A-Z][a-z]*|Bom\s*CR|DLT|Comp\s*Cas|SCALE|JT)\s+\d+)",
        )
        .expect("valid standalone cite regex")
    });

    for caps in standalone_re.captures_iter(clean_text) {
        let full = caps.get(0).expect("group 0");
        let raw_cite = norm_cite(caps.get(1).expect("group 1").as_str());
        if cite_seen.insert(raw_cite.to_lowercase()) {
            let ctx = context_window(clean_text, full.start(), full.end(), 100);
            let treatment = detect_precedent_treatment(&ctx).to_string();
            results.push(PrecedentItem {
                case_name: None,
                citation: Some(raw_cite),
                doc_id: None,
                url: None,
                treatment: Some(treatment),
                context: Some(ctx),
            });
        }
    }

    results
}

fn extract_title(soup: &Html, doc_id: &str) -> String {
    let sel = Selector::parse("h2.doc_title, h1.doc_title").expect("valid selector");
    if let Some(el) = soup.select(&sel).next() {
        let text = element_text_joined(el, " ");
        if !text.is_empty() {
            return text;
        }
    }
    let title_sel = Selector::parse("title").expect("valid selector");
    if let Some(el) = soup.select(&title_sel).next() {
        let text = element_text_joined(el, " ");
        if !text.is_empty() {
            return text;
        }
    }
    format!("Document {}", doc_id)
}

fn extract_court(soup: &Html) -> Option<String> {
    let main_sel = Selector::parse("h3.docsource_main, div.docsource_main").expect("valid selector");
    if let Some(el) = soup.select(&main_sel).next() {
        let t = element_text_joined(el, " ");
        if !t.is_empty() {
            return Some(t);
        }
    }
    let h3_sel = Selector::parse("h3").expect("valid selector");
    for el in soup.select(&h3_sel) {
        let t = element_text_joined(el, " ");
        let lower = t.to_lowercase();
        if lower.contains("court") || lower.contains("tribunal") {
            return Some(t);
        }
    }
    None
}

fn extract_bench(soup: &Html, full_text: &str) -> Option<String> {
    let bench_sel = Selector::parse("h3.doc_bench, div.doc_bench").expect("valid selector");
    if let Some(el) = soup.select(&bench_sel).next() {
        static PREFIX_RE: OnceLock<Regex> = OnceLock::new();
        let re = PREFIX_RE.get_or_init(|| Regex::new(r"(?i)^Bench:\s*").expect("valid regex"));
        let raw = element_text_joined(el, " ");
        let cleaned = re.replace(&raw, "").trim().to_string();
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    static CORAM_RE: OnceLock<Regex> = OnceLock::new();
    let coram_re = CORAM_RE.get_or_init(|| {
        Regex::new(r"(?i)CORAM\s*:\s*([^,\n]+(?:,[^,\n]+)?)").expect("valid coram regex")
    });
    coram_re
        .captures(full_text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

fn extract_citations(soup: &Html) -> Option<String> {
    let cit_sel = Selector::parse("h3.doc_citations, div.doc_citations").expect("valid selector");
    let el = soup.select(&cit_sel).next()?;
    static PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    let re = PREFIX_RE
        .get_or_init(|| Regex::new(r"(?i)^Equivalent citations:\s*").expect("valid regex"));
    let raw = element_text_joined(el, " ");
    let cleaned = re.replace(&raw, "").trim().to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn extract_cite_counts(soup: &Html) -> (usize, usize) {
    let sel = Selector::parse("div.covers, span.covers, div.citetop, span.citetop").expect("valid selector");
    let Some(el) = soup.select(&sel).next() else {
        return (0, 0);
    };
    let text = element_text_joined(el, " ");
    static C_RE: OnceLock<Regex> = OnceLock::new();
    static CB_RE: OnceLock<Regex> = OnceLock::new();
    let c_re = C_RE.get_or_init(|| Regex::new(r"Cites\s*(\d+)").expect("valid regex"));
    let cb_re = CB_RE.get_or_init(|| Regex::new(r"Cited\s*by\s*(\d+)").expect("valid regex"));
    let cites = c_re
        .captures(&text)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    let cited_by = cb_re
        .captures(&text)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    (cites, cited_by)
}

fn extract_judgment_text(container: ElementRef) -> (String, String) {
    let elem_sel = Selector::parse("h1, h2, h3, h4, pre, p, blockquote").expect("valid selector");
    let mut text_lines = Vec::new();
    let mut md_lines = Vec::new();

    for elem in container.select(&elem_sel) {
        let classes: Vec<&str> = elem.value().classes().collect();
        if classes.contains(&"premium-banner") || classes.contains(&"docoptions") {
            continue;
        }
        let elem_text = element_text_joined(elem, " ");
        if elem_text.is_empty() {
            continue;
        }
        match elem.value().name() {
            "h1" | "h2" => {
                text_lines.push(format!("\n{}\n", elem_text.to_uppercase()));
                md_lines.push(format!("\n## {}\n", elem_text));
            }
            "h3" | "h4" => {
                text_lines.push(format!("\n{}\n", elem_text));
                md_lines.push(format!("\n### {}\n", elem_text));
            }
            "blockquote" => {
                text_lines.push(format!("    {}\n", elem_text));
                md_lines.push(format!("> {}\n", elem_text));
            }
            "pre" => {
                text_lines.push(format!("{}\n", elem_text));
                md_lines.push(format!("```\n{}\n```\n", elem_text));
            }
            _ => {
                text_lines.push(format!("{}\n", elem_text));
                md_lines.push(format!("{}\n", elem_text));
            }
        }
    }

    (
        text_lines.join("\n").trim().to_string(),
        md_lines.join("\n").trim().to_string(),
    )
}

fn extract_cited_links(soup: &Html) -> (Vec<String>, Vec<String>) {
    static LINK_RE: OnceLock<Regex> = OnceLock::new();
    let re = LINK_RE.get_or_init(|| Regex::new(r"/doc(?:fragment)?/(\d+)/").expect("valid regex"));
    let a_sel = Selector::parse("a[href]").expect("valid selector");
    let mut ids = Vec::new();
    let mut urls = Vec::new();
    let mut seen = HashSet::new();

    for a in soup.select(&a_sel) {
        let Some(href) = a.value().attr("href").map(str::trim) else {
            continue;
        };
        if let Some(caps) = re.captures(href) {
            let id = caps.get(1).expect("group 1").as_str().to_string();
            if seen.insert(id.clone()) {
                ids.push(id);
                urls.push(href.to_string());
            }
        }
    }
    (ids, urls)
}

fn extract_case_type_number(title: &str) -> (Option<String>, Option<String>) {
    static P1: OnceLock<Regex> = OnceLock::new();
    static P2: OnceLock<Regex> = OnceLock::new();
    let p1 = P1.get_or_init(|| Regex::new(r"(?i)^(.+?)\s+v[\.s]*\s+.+?\s+\(([^)]+)\)").expect("valid regex"));
    let p2 = P2.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)\s+vs\.?\s+.+?\s+on\s+.+?\s+\(([^)]+)\)").expect("valid regex")
    });
    for re in [p1, p2] {
        if let Some(caps) = re.captures(title) {
            return (
                caps.get(1).map(|m| m.as_str().trim().to_string()),
                caps.get(2).map(|m| m.as_str().trim().to_string()),
            );
        }
    }
    (None, None)
}

fn extract_parties(title: &str) -> Option<String> {
    if title.is_empty() {
        return None;
    }
    static ON_RE: OnceLock<Regex> = OnceLock::new();
    static PAREN_RE: OnceLock<Regex> = OnceLock::new();
    let on_re = ON_RE.get_or_init(|| {
        Regex::new(r"(?i)\s+on\s+\d{1,2}(?:st|nd|rd|th)?\s+[A-Za-z]+,?\s+\d{4}.*$").expect("valid regex")
    });
    let paren_re = PAREN_RE.get_or_init(|| Regex::new(r"\s+\([^)]*\)\s*$").expect("valid regex"));
    let c1 = on_re.replace(title, "");
    let c2 = paren_re.replace(&c1, "");
    let trimmed = c2.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_acts_and_sections(source_text: &str) -> (Vec<String>, Vec<String>) {
    let mut acts = BTreeSet::new();
    let mut sections = BTreeSet::new();

    static ACT_RE1: OnceLock<Regex> = OnceLock::new();
    static ACT_RE2: OnceLock<Regex> = OnceLock::new();
    static ACT_RE3: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();

    let act1 = ACT_RE1.get_or_init(|| {
        Regex::new(
            r"\b(?:The\s+)?([A-Z][A-Za-z0-9&.\-]*(?:\s+(?:of|and|for|to|in|the|[A-Z][A-Za-z0-9&.\-]*))*?\s+(?:Act|Code|Sanhita|Adhiniyam|Rules)(?:,?\s*(?:18|19|20)\d{2})?)\b",
        )
        .expect("valid act1 regex")
    });
    let act2 = ACT_RE2.get_or_init(|| {
        Regex::new(r"\b(Code\s+of\s+(?:Civil|Criminal)\s+Procedure(?:,?\s*(?:18|19|20)\d{2})?)\b")
            .expect("valid act2 regex")
    });
    let act3 = ACT_RE3.get_or_init(|| Regex::new(r"\b(Constitution\s+of\s+India)\b").expect("valid act3 regex"));
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").expect("valid ws regex"));

    let bad_prefixes = ["Whether ", "Section ", "Article ", "Order ", "Under "];
    for re in [act1, act2, act3] {
        for caps in re.captures_iter(source_text) {
            if let Some(m) = caps.get(1) {
                let normalized = ws_re.replace_all(m.as_str(), " ").trim().to_string();
                if normalized.len() >= 5
                    && normalized.len() <= 90
                    && !bad_prefixes.iter().any(|p| normalized.starts_with(p))
                {
                    acts.insert(normalized);
                }
            }
        }
    }

    static SEC_RE1: OnceLock<Regex> = OnceLock::new();
    static SEC_RE2: OnceLock<Regex> = OnceLock::new();
    static SEC_RE3: OnceLock<Regex> = OnceLock::new();
    static SEC_RE4: OnceLock<Regex> = OnceLock::new();
    let sec_res = [
        SEC_RE1.get_or_init(|| Regex::new(r"(?i)\bsection\s+(\d+[A-Za-z0-9\-/\(\)]*)").expect("regex")),
        SEC_RE2.get_or_init(|| Regex::new(r"(?i)\bs\.\s*(\d+[A-Za-z0-9\-/\(\)]*)").expect("regex")),
        SEC_RE3.get_or_init(|| Regex::new(r"(?i)\barticle\s+(\d+[A-Za-z0-9\-/\(\)]*)").expect("regex")),
        SEC_RE4.get_or_init(|| {
            Regex::new(r"(?i)\b(order\s+[ivxlcdm\d]+\s+rule\s+\d+[A-Za-z0-9\-/]*)").expect("regex")
        }),
    ];

    for re in sec_res {
        for caps in re.captures_iter(source_text) {
            if let Some(m) = caps.get(1) {
                let val = m.as_str().trim_end_matches(|c: char| ",.;:".contains(c)).to_string();
                if !val.is_empty() {
                    sections.insert(val);
                }
            }
        }
    }

    (acts.into_iter().collect(), sections.into_iter().collect())
}

fn extract_issues(clean_text: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut seen = HashSet::new();

    static INTRO_RES: OnceLock<Vec<Regex>> = OnceLock::new();
    let intro_res = INTRO_RES.get_or_init(|| {
        vec![
            Regex::new(r"(?i)(?:issues?|questions?|points?)\s+(?:framed|arising|for\s+(?:consideration|determination|decision))\s*[:\-]?\s*").expect("regex"),
            Regex::new(r"(?i)following\s+(?:questions?|issues?|points?)\s+arise[^\n:]*[:\-]\s*").expect("regex"),
            Regex::new(r"(?i)substantial\s+questions?\s+of\s+law[^\n:]*[:\-]\s*").expect("regex"),
        ]
    });

    static BULLET_RE: OnceLock<Regex> = OnceLock::new();
    let bullet_re = BULLET_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:(?:\n|^|\s+)(?:\(\d+\)|\([ivxlcdm]+\))\s*[\.\:\-]?\s*|(?:\n|^)(?:\d+|[ivxlcdm]+)\s*[\.\:\-]\s*)")
            .expect("valid bullet regex")
    });

    for re in intro_res {
        for m in re.find_iter(clean_text) {
            let rest = &clean_text[m.end()..];
            let block = rest.split("\n\n").next().unwrap_or(rest).trim();
            for item in bullet_re.split(block) {
                let cleaned = item.trim();
                if cleaned.len() > 15 && seen.insert(cleaned.to_string()) {
                    issues.push(cleaned.to_string());
                }
            }
        }
    }

    static WHETHER_RE: OnceLock<Regex> = OnceLock::new();
    let whether_re = WHETHER_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|\n|[\.\?]\s+|\(\d+\)\s+)(Whether\s+[^\.\?\n]{15,400}\?)").expect("regex")
    });
    for caps in whether_re.captures_iter(clean_text) {
        if let Some(m) = caps.get(1) {
            let q = m.as_str().trim();
            if seen.insert(q.to_string()) {
                issues.push(q.to_string());
            }
        }
    }

    issues
}

fn extract_blockquotes(soup: &Html) -> Vec<String> {
    let sel = Selector::parse("blockquote").expect("valid selector");
    soup.select(&sel)
        .map(|el| element_text_joined(el, " "))
        .filter(|s| !s.is_empty())
        .collect()
}

fn extract_conclusion_and_operative_order(
    text_lower: &str,
    blockquotes: &[String],
    clean_text: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let disposition_map: &[(&str, &str)] = &[
        ("petition partly allowed", "Petition Partly Allowed"),
        ("appeal partly allowed", "Appeal Partly Allowed"),
        ("writ petition dismissed", "Writ Petition Dismissed"),
        ("writ petition allowed", "Writ Petition Allowed"),
        ("petition allowed", "Petition Allowed"),
        ("petition dismissed", "Petition Dismissed"),
        ("appeal allowed", "Appeal Allowed"),
        ("appeal dismissed", "Appeal Dismissed"),
        ("application allowed", "Application Allowed"),
        ("application rejected", "Application Rejected"),
        ("application dismissed", "Application Dismissed"),
        ("rule made absolute", "Rule Made Absolute"),
        ("rule discharged", "Rule Discharged"),
        ("ad-interim relief granted", "Ad-Interim Relief Granted"),
        ("interim relief granted", "Interim Relief Granted"),
        ("stand over", "Adjourned / Stood Over"),
        ("stood over", "Adjourned / Stood Over"),
        ("matter is adjourned", "Adjourned"),
        ("ordered accordingly", "Ordered Accordingly"),
    ];

    let mut outcome = None;
    for &(phrase, label) in disposition_map {
        if text_lower.contains(phrase) {
            outcome = Some(label.to_string());
            break;
        }
    }

    static PAGE_STAMP_RE: OnceLock<Regex> = OnceLock::new();
    static ASSOC_RE: OnceLock<Regex> = OnceLock::new();
    let page_re = PAGE_STAMP_RE.get_or_init(|| Regex::new(r"(?is)\s*Page\s+\d+/\d+.*$").expect("regex"));
    let assoc_re = ASSOC_RE.get_or_init(|| Regex::new(r"(?is)\s*\(\s*ASSOCIATE\s*\).*$").expect("regex"));

    let mut operative_order: Option<String> = None;

    static PC_RE: OnceLock<Regex> = OnceLock::new();
    let pc_re = PC_RE.get_or_init(|| Regex::new(r"(?i)P\.?C\.?\s*:\s*").expect("regex"));
    if let Some(m) = pc_re.find(clean_text) {
        let rest = &clean_text[m.end()..];
        static SIGN_OFF_RE: OnceLock<Regex> = OnceLock::new();
        let sign_re = SIGN_OFF_RE.get_or_init(|| Regex::new(r"\n\s*\([A-Z\s]+\)").expect("regex"));
        let end = sign_re.find(rest).map(|s| s.start()).unwrap_or(rest.len());
        let raw = &rest[..end];
        let c1 = page_re.replace(raw, "");
        let c2 = assoc_re.replace(&c1, "");
        let cleaned = c2.trim();
        if !cleaned.is_empty() {
            operative_order = Some(cleaned.to_string());
        }
    }

    if operative_order.is_none() {
        for bq in blockquotes {
            let c1 = page_re.replace(bq, "");
            let c2 = assoc_re.replace(&c1, "");
            let cleaned = c2.trim();
            let lower = cleaned.to_lowercase();
            if !cleaned.is_empty()
                && (lower.contains("stand over") || lower.contains("order") || lower.contains("directed"))
            {
                operative_order = Some(cleaned.to_string());
                break;
            }
        }
    }

    if operative_order.is_none() {
        static ORDER_RE: OnceLock<Regex> = OnceLock::new();
        let order_re = ORDER_RE.get_or_init(|| {
            Regex::new(r"(?i)(?:^|\n)\s*(?:ORDER|OPERATIVE ORDER|DIRECTIONS)\s*(?:[:\-]|\n)\s*").expect("regex")
        });
        if let Some(m) = order_re.find(clean_text) {
            let rest = &clean_text[m.end()..];
            let block = rest.split("\n\n\n").next().unwrap_or(rest).trim();
            if !block.is_empty() {
                operative_order = Some(truncate_chars(block, 1000));
            }
        }
    }

    let conclusion = operative_order
        .clone()
        .or_else(|| outcome.as_ref().map(|o| format!("The matter was decided as: {}.", o)));

    (outcome, conclusion, operative_order)
}

fn extract_arguments(clean_text: &str) -> Vec<ArgumentItem> {
    static ARG_RE1: OnceLock<Regex> = OnceLock::new();
    static ARG_RE2: OnceLock<Regex> = OnceLock::new();
    let re1 = ARG_RE1.get_or_init(|| {
        Regex::new(
            r"(?i)((?:Mr\.|Ms\.|Dr\.|learned\s+(?:Senior\s+)?(?:Advocate|Counsel)|counsel\s+for\s+[a-zA-Z\s]+)[^\.\n]{5,100}?(?:submitted|contended|argued|urged|pleaded)\s+that)\s+([^\n]{20,500})",
        )
        .expect("regex")
    });
    let re2 = ARG_RE2.get_or_init(|| {
        Regex::new(
            r"(?i)(On\s+behalf\s+of\s+the\s+(?:Petitioner|Appellant|Respondent|Applicant|Defendant)[^\.\n]{0,80}?(?:it\s+was\s+submitted|it\s+is\s+contended)\s+that)\s+([^\n]{20,500})",
        )
        .expect("regex")
    });

    let mut args = Vec::new();
    for re in [re1, re2] {
        for caps in re.captures_iter(clean_text) {
            args.push(ArgumentItem {
                party_or_counsel: caps.get(1).expect("g1").as_str().trim().to_string(),
                arguments: caps.get(2).expect("g2").as_str().trim().to_string(),
            });
        }
    }
    args
}

fn extract_advocates(soup: &Html) -> Vec<String> {
    let sel = Selector::parse("p, div, pre").expect("valid selector");
    let markers = [
        "Mr.",
        "Ms.",
        "Dr.",
        "Advocate",
        "Amicus Curiae",
        "Liquidator",
        "i/b",
        "for Plaintiff",
        "for Defendant",
        "for Respondent",
        "for Appellant",
        "for Petitioner",
    ];
    static WS_RE: OnceLock<Regex> = OnceLock::new();
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").expect("regex"));

    let mut advocates = Vec::new();
    let mut seen = HashSet::new();

    for elem in soup.select(&sel) {
        let p_text = element_text_joined(elem, " ");
        if !markers.iter().any(|m| p_text.contains(m)) {
            continue;
        }
        for line in p_text.split(';').flat_map(|s| s.split("\n\n")) {
            let line_clean = ws_re.replace_all(line, " ").trim().trim_end_matches(';').to_string();
            if line_clean.is_empty()
                || line_clean.starts_with("CORAM")
                || line_clean.starts_with("DATE")
                || line_clean.starts_with("P.C.")
            {
                continue;
            }
            if line_clean.len() > 10
                && markers.iter().any(|m| line_clean.contains(m))
                && seen.insert(line_clean.clone())
            {
                advocates.push(line_clean);
            }
        }
    }
    advocates
}

fn extract_connected_cases(clean_text: &str) -> Vec<String> {
    static CONN_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();
    let re = CONN_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b((?:CHAMBER SUMMONS|ADMIRALTY SUITS?|COMMERCIAL ADMIRALTY SUITS?|COMMERCIAL SUIT|NOTICE OF MOTION|WRIT PETITION|CIVIL APPEAL|SPECIAL LEAVE PETITION)\s*(?:\([A-Z\s]+\))?\s*(?:LODGING)?\s*(?:NO\.)?\s*\d+\s+OF\s+\d{4}(?:\s+In\s+(?:[A-Z\s]+)?\d+\s+OF\s+\d{4})?)",
        )
        .expect("regex")
    });
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").expect("regex"));

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for caps in re.captures_iter(clean_text) {
        let s = ws_re.replace_all(caps.get(1).expect("g1").as_str().trim(), " ").to_string();
        if !s.is_empty() && seen.insert(s.clone()) {
            out.push(s);
        }
    }
    out
}

fn clean_case_name(name: Option<&str>) -> Option<String> {
    let mut cleaned = name?.trim().to_string();
    static LEAD_RE: OnceLock<Regex> = OnceLock::new();
    static TRAIL_RE: OnceLock<Regex> = OnceLock::new();
    let lead_re = LEAD_RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(?:however|also|furthermore|in\s+the\s+case\s+of|in\s+re|the\s+judgment\s+in|the\s+decision\s+in|the\s+ruling\s+in|judgment\s+of|in|per|and|see)\s*,?\s*",
        )
        .expect("regex")
    });
    let trail_re = TRAIL_RE.get_or_init(|| {
        Regex::new(r"(?i)\s+(?:reported\s+in|in|supra|held\s+in|decision\s+in)$").expect("regex")
    });

    loop {
        let prev = cleaned.clone();
        cleaned = lead_re.replace(&cleaned, "").trim().to_string();
        cleaned = trail_re.replace(&cleaned, "").trim().to_string();
        if cleaned == prev {
            break;
        }
    }
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn norm_cite(raw: &str) -> String {
    static WS_RE: OnceLock<Regex> = OnceLock::new();
    static YR_PAREN_RE: OnceLock<Regex> = OnceLock::new();
    let ws = WS_RE.get_or_init(|| Regex::new(r"\s+").expect("regex"));
    let yr = YR_PAREN_RE.get_or_init(|| Regex::new(r"^\d{4}\)").expect("regex"));
    let mut s = ws.replace_all(raw.trim(), " ").to_string();
    if yr.is_match(&s) || (s.ends_with(')') && !s.starts_with('(')) {
        s.insert(0, '(');
    }
    s
}

fn context_window(text: &str, byte_start: usize, byte_end: usize, pad_chars: usize) -> String {
    let before = &text[..byte_start];
    let after = &text[byte_end..];
    let start_offset = before
        .char_indices()
        .rev()
        .nth(pad_chars.saturating_sub(1))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let end_offset = after
        .char_indices()
        .nth(pad_chars)
        .map(|(i, _)| byte_end + i)
        .unwrap_or(text.len());
    text[start_offset..end_offset].replace('\n', " ").trim().to_string()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn element_text_joined(el: ElementRef, sep: &str) -> String {
    el.text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[allow(clippy::too_many_arguments)]
fn build_clean_html(
    title: &str,
    court: Option<&str>,
    bench: Option<&str>,
    citations: Option<&str>,
    judgment_date: Option<&str>,
    clean_text: &str,
    issues: &[String],
    conclusion: Option<&str>,
    operative_order: Option<&str>,
    precedents: &[PrecedentItem],
    arguments: &[ArgumentItem],
    advocates: &[String],
    connected_cases: &[String],
) -> String {
    let mut out = String::with_capacity(clean_text.len() + 2048);
    out.push_str("<!DOCTYPE html><html><head><meta charset=\"utf-8\">");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">");
    out.push_str(&format!("<title>{}</title>", html_escape(title)));
    out.push_str("<style>body{font-family:system-ui,sans-serif;line-height:1.6;color:#1e293b;background:#f8fafc;padding:24px}.ik-clean-document{max-width:960px;margin:0 auto;background:#fff;border:1px solid #e2e8f0;border-radius:8px;padding:32px 40px}.ik-metadata{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:12px;background:#f1f5f9;padding:16px;border-radius:6px;margin-bottom:24px}.ik-section{margin-bottom:24px}.ik-precedent-card{background:#f8fafc;border-left:4px solid #3b82f6;padding:10px 14px;margin-bottom:8px}.ik-treatment{font-size:.75rem;text-transform:uppercase;font-weight:bold;background:#dbeafe;color:#1d4ed8;padding:2px 6px;border-radius:4px;margin-left:6px}.ik-operative-order{background:#ecfdf5;border-left:6px solid #10b981;padding:18px;border-radius:6px;margin-top:24px}</style>");
    out.push_str("</head><body><div class=\"ik-clean-document\">");
    out.push_str(&format!("<header class=\"ik-doc-header\"><h1>{}</h1></header>", html_escape(title)));

    out.push_str("<section class=\"ik-metadata\">");
    for (label, val) in [
        ("Court", court),
        ("Bench / Coram", bench),
        ("Judgment Date", judgment_date),
        ("Equivalent Citations", citations),
    ] {
        if let Some(v) = val {
            out.push_str(&format!("<p><strong>{}: </strong>{}</p>", label, html_escape(v)));
        }
    }
    out.push_str("</section>");

    if !connected_cases.is_empty() {
        out.push_str(&format!("<section class=\"ik-section\"><h3>Connected Suits ({})</h3><ul>", connected_cases.len()));
        for c in connected_cases {
            out.push_str(&format!("<li>{}</li>", html_escape(c)));
        }
        out.push_str("</ul></section>");
    }

    if !advocates.is_empty() {
        out.push_str("<section class=\"ik-section\"><h3>Appearances</h3><ul>");
        for adv in advocates {
            out.push_str(&format!("<li>{}</li>", html_escape(adv)));
        }
        out.push_str("</ul></section>");
    }

    if !issues.is_empty() {
        out.push_str("<section class=\"ik-section\"><h3>Issues &amp; Questions of Law</h3><ol>");
        for iss in issues {
            out.push_str(&format!("<li>{}</li>", html_escape(iss)));
        }
        out.push_str("</ol></section>");
    }

    if !precedents.is_empty() {
        out.push_str("<section class=\"ik-section\"><h3>Precedents Analyzed</h3>");
        for p in precedents {
            let label = p.case_name.as_deref().or(p.citation.as_deref()).unwrap_or("Cited Authority");
            out.push_str(&format!("<div class=\"ik-precedent-card\"><strong>{}</strong>", html_escape(label)));
            if let Some(ref t) = p.treatment {
                out.push_str(&format!("<span class=\"ik-treatment\">{}</span>", html_escape(t)));
            }
            if let (Some(ref c), Some(_)) = (&p.citation, &p.case_name) {
                out.push_str(&format!("<div>{}</div>", html_escape(c)));
            }
            out.push_str("</div>");
        }
        out.push_str("</section>");
    }

    if !arguments.is_empty() {
        out.push_str("<section class=\"ik-section\"><h3>Submissions &amp; Arguments</h3>");
        for arg in arguments {
            out.push_str(&format!(
                "<p><strong>{}: </strong>{}</p>",
                html_escape(&arg.party_or_counsel),
                html_escape(&arg.arguments)
            ));
        }
        out.push_str("</section>");
    }

    out.push_str("<main class=\"ik-judgment-body\">");
    for para in clean_text.split("\n\n").filter(|p| !p.trim().is_empty()) {
        out.push_str(&format!("<p>{}</p>", html_escape(para.trim())));
    }
    out.push_str("</main>");

    if let Some(op) = operative_order.or(conclusion) {
        out.push_str(&format!(
            "<section class=\"ik-operative-order\"><h3>Operative Order / Conclusion</h3><p>{}</p></section>",
            html_escape(op)
        ));
    }

    out.push_str("</div></body></html>");
    out
}
