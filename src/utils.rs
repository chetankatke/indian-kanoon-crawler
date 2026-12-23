//! Shared date parsing, ISO normalization, and path-segment sanitization utilities.

use chrono::NaiveDate;
use regex::Regex;
use std::sync::OnceLock;

const DATE_FORMATS: &[&str] = &[
    "%d %B %Y",
    "%d %b %Y",
    "%Y-%m-%d",
    "%d-%m-%Y",
    "%d/%m/%Y",
    "%d.%m.%Y",
    "%B %d %Y",
    "%b %d %Y",
];

fn ordinal_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(\d{1,2})(?:st|nd|rd|th)\b").expect("valid ordinal regex"))
}

fn whitespace_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").expect("valid whitespace regex"))
}

fn non_word_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^\w\s-]").expect("valid non-word regex"))
}

fn sep_collapse_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[-\s]+").expect("valid separator regex"))
}

/// Parse common Indian court judgment date formats into a [`NaiveDate`].
pub fn parse_judgment_date(input: Option<&str>) -> Option<NaiveDate> {
    let raw = input?.trim();
    if raw.is_empty() {
        return None;
    }

    let without_ordinals = ordinal_re().replace_all(raw, "$1");
    let no_commas = without_ordinals.replace(',', " ");
    let cleaned = whitespace_re().replace_all(no_commas.trim(), " ");
    if cleaned.is_empty() {
        return None;
    }

    for fmt in DATE_FORMATS {
        if let Ok(dt) = NaiveDate::parse_from_str(cleaned.as_ref(), fmt) {
            return Some(dt);
        }
    }
    None
}

/// Normalize a judgment date string to ISO-8601 (`YYYY-MM-DD`).
pub fn normalize_judgment_date_iso(input: Option<&str>) -> Option<String> {
    parse_judgment_date(input).map(|d| d.format("%Y-%m-%d").to_string())
}

/// Extract `(YYYY, MM, DD)` folder components from a judgment date string.
pub fn extract_date_parts(input: Option<&str>) -> Option<(String, String, String)> {
    parse_judgment_date(input).map(|d| {
        (
            format!("{:04}", chrono::Datelike::year(&d)),
            format!("{:02}", chrono::Datelike::month(&d)),
            format!("{:02}", chrono::Datelike::day(&d)),
        )
    })
}

/// Sanitize a string for safe use as a single directory or file name segment,
/// neutralizing path traversal separators and special characters.
pub fn sanitize_path_segment(name: Option<&str>, default: &str) -> String {
    let Some(raw) = name else {
        return default.to_string();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return default.to_string();
    }

    let replaced_slashes = trimmed.replace(['/', '\\'], "_");
    let stripped = non_word_re().replace_all(&replaced_slashes, "");
    let lowered = stripped.trim().to_lowercase();
    let collapsed = sep_collapse_re().replace_all(&lowered, "_");
    let final_seg = collapsed.trim_matches(|c| c == '_' || c == '.');
    if final_seg.is_empty() {
        default.to_string()
    } else {
        final_seg.to_string()
    }
}
