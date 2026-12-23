//! Shepardizing / precedent treatment rollup to compute good-law signals
//! from incoming edges in `document_citations`.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Aggregate authority status of a judgment based on subsequent judicial treatment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoodLawSignal {
    Overruled,
    Doubted,
    Distinguished,
    GoodLaw,
    Neutral,
}

impl GoodLawSignal {
    pub fn badge(self) -> &'static str {
        match self {
            GoodLawSignal::Overruled => "🔴 OVERRULED",
            GoodLawSignal::Doubted => "🟠 DOUBTED",
            GoodLawSignal::Distinguished => "🟡 DISTINGUISHED",
            GoodLawSignal::GoodLaw => "🟢 GOOD LAW",
            GoodLawSignal::Neutral => "⚪ CITED / NEUTRAL",
        }
    }
}

impl fmt::Display for GoodLawSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.badge())
    }
}

/// Counts of incoming judicial treatments by category.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreatmentBreakdown {
    pub overruled: usize,
    pub doubted: usize,
    pub distinguished: usize,
    pub relied_upon: usize,
    pub referred_or_cited: usize,
}

/// Metadata about a subsequent citing case and how it treated the target precedent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitingAuthority {
    pub source_doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub bench: Option<String>,
    pub estimated_bench_size: usize,
    pub judgment_date: Option<String>,
    pub judgment_date_iso: Option<String>,
    pub treatment: String,
    pub context: Option<String>,
    pub higher_or_equal_court: bool,
    pub larger_or_equal_bench: bool,
}

/// Full Shepardizing rollup report for a judgment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShepardReport {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub bench: Option<String>,
    pub estimated_bench_size: usize,
    pub signal: GoodLawSignal,
    pub status_summary: String,
    pub authoritative_warning: Option<String>,
    pub breakdown: TreatmentBreakdown,
    pub negative_authorities: Vec<CitingAuthority>,
    pub positive_authorities: Vec<CitingAuthority>,
}

/// Rank Indian courts in the precedent hierarchy (`Supreme Court = 3`, `High Court = 2`,
/// `Tribunal/District = 1`, `Unknown = 0`).
pub fn court_hierarchy_rank(court: Option<&str>) -> u8 {
    let Some(c) = court else {
        return 0;
    };
    let lower = c.to_lowercase();
    if lower.contains("supreme court") {
        3
    } else if lower.contains("high court") || lower.ends_with(" hc") {
        2
    } else if lower.contains("tribunal")
        || lower.contains("district")
        || lower.contains("sessions")
        || lower.contains("nclt")
        || lower.contains("nclat")
        || lower.contains("itat")
    {
        1
    } else {
        0
    }
}

/// Estimate bench strength from a bench/coram string.
pub fn estimate_bench_size(bench: Option<&str>) -> usize {
    let Some(b) = bench else {
        return 1;
    };
    let trimmed = b.trim();
    if trimmed.is_empty() {
        return 1;
    }
    let lower = trimmed.to_lowercase();
    if lower.contains("constitution bench") {
        return 5;
    }
    if lower.contains("full bench") {
        return 3;
    }
    if lower.contains("division bench") {
        return 2;
    }
    // Count comma- and " and "-separated judges (e.g. "H.J. Kania, Fazal Ali, and Patanjali Sastri")
    let normalized = lower.replace(" and ", ",");
    let count = normalized
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .count();
    count.max(1)
}

/// Priority ordering so the strongest treatment wins when multiple references point to the same case.
pub fn treatment_priority(treatment: &str) -> u8 {
    match treatment.to_lowercase().as_str() {
        "overruled" => 5,
        "doubted" => 4,
        "distinguished" => 3,
        "relied upon" => 2,
        "referred" => 1,
        _ => 0,
    }
}

/// Raw incoming edge fetched from SQLite before computing hierarchy signals.
#[derive(Debug, Clone)]
pub struct RawIncomingEdge {
    pub source_doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub bench: Option<String>,
    pub judgment_date: Option<String>,
    pub judgment_date_iso: Option<String>,
    pub treatment: String,
    pub context: Option<String>,
}

/// Compute a [`ShepardReport`] from target document metadata and incoming citation edges.
pub fn build_shepard_report(
    doc_id: &str,
    title: &str,
    court: Option<&str>,
    bench: Option<&str>,
    incoming: Vec<RawIncomingEdge>,
) -> ShepardReport {
    let target_rank = court_hierarchy_rank(court);
    let target_bench_size = estimate_bench_size(bench);

    let mut breakdown = TreatmentBreakdown::default();
    let mut negative = Vec::new();
    let mut positive = Vec::new();
    let mut authoritative_overrule: Option<CitingAuthority> = None;

    for edge in incoming {
        let tr_lower = edge.treatment.to_lowercase();
        let src_rank = court_hierarchy_rank(edge.court.as_deref());
        let src_bench = estimate_bench_size(edge.bench.as_deref());
        let higher_or_equal_court = src_rank >= target_rank && src_rank > 0;
        let larger_or_equal_bench = src_bench >= target_bench_size;

        let auth = CitingAuthority {
            source_doc_id: edge.source_doc_id,
            title: edge.title,
            court: edge.court,
            bench: edge.bench,
            estimated_bench_size: src_bench,
            judgment_date: edge.judgment_date,
            judgment_date_iso: edge.judgment_date_iso,
            treatment: tr_lower.clone(),
            context: edge.context,
            higher_or_equal_court,
            larger_or_equal_bench,
        };

        match tr_lower.as_str() {
            "overruled" => {
                breakdown.overruled += 1;
                if authoritative_overrule.is_none()
                    || (auth.higher_or_equal_court && auth.larger_or_equal_bench)
                {
                    authoritative_overrule = Some(auth.clone());
                }
                negative.push(auth);
            }
            "doubted" => {
                breakdown.doubted += 1;
                negative.push(auth);
            }
            "distinguished" => {
                breakdown.distinguished += 1;
                negative.push(auth);
            }
            "relied upon" => {
                breakdown.relied_upon += 1;
                positive.push(auth);
            }
            _ => {
                breakdown.referred_or_cited += 1;
                positive.push(auth);
            }
        }
    }

    let (signal, status_summary, authoritative_warning) = if breakdown.overruled > 0 {
        let warn = authoritative_overrule.as_ref().map(|a| {
            let authority_note = if a.higher_or_equal_court && a.larger_or_equal_bench {
                "by a higher/equal court with a larger/equal bench"
            } else if a.higher_or_equal_court {
                "by a higher/equal court"
            } else {
                "in subsequent proceedings (verify court hierarchy)"
            };
            format!(
                "Warning: This precedent was marked OVERRULED by '{}' (Doc #{}) {}.",
                a.title, a.source_doc_id, authority_note
            )
        });
        (
            GoodLawSignal::Overruled,
            format!(
                "Overruled {} time(s); relied upon {} time(s); distinguished {} time(s).",
                breakdown.overruled, breakdown.relied_upon, breakdown.distinguished
            ),
            warn,
        )
    } else if breakdown.doubted > 0 {
        (
            GoodLawSignal::Doubted,
            format!(
                "Doubted {} time(s); distinguished {} time(s); relied upon {} time(s).",
                breakdown.doubted, breakdown.distinguished, breakdown.relied_upon
            ),
            Some(format!(
                "Caution: Subsequent authority ({} case(s)) doubted this precedent.",
                breakdown.doubted
            )),
        )
    } else if breakdown.distinguished > 0 {
        (
            GoodLawSignal::Distinguished,
            format!(
                "Distinguished {} time(s); relied upon {} time(s).",
                breakdown.distinguished, breakdown.relied_upon
            ),
            None,
        )
    } else if breakdown.relied_upon > 0 {
        (
            GoodLawSignal::GoodLaw,
            format!(
                "Relied upon {} time(s) with no adverse treatment recorded.",
                breakdown.relied_upon
            ),
            None,
        )
    } else {
        (
            GoodLawSignal::Neutral,
            format!(
                "Cited or referred {} time(s) with no explicit positive or negative treatment.",
                breakdown.referred_or_cited
            ),
            None,
        )
    };

    ShepardReport {
        doc_id: doc_id.to_string(),
        title: title.to_string(),
        court: court.map(ToString::to_string),
        bench: bench.map(ToString::to_string),
        estimated_bench_size: target_bench_size,
        signal,
        status_summary,
        authoritative_warning,
        breakdown,
        negative_authorities: negative,
        positive_authorities: positive,
    }
}
