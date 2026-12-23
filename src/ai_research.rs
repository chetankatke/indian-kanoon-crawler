//! Offline heuristic legal research engine: topic classification, case briefing,
//! embedding-ready chunking, and smoothed TF-IDF document similarity.

use crate::doc_parser::DocumentData;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

struct TopicRule {
    topic: &'static str,
    keywords: &'static [&'static str],
    acts: &'static [&'static str],
}

const LEGAL_TOPIC_RULES: &[TopicRule] = &[
    TopicRule {
        topic: "Admiralty & Maritime Law",
        keywords: &[
            "admiralty", "vessel", "ship", "cargo", "imo", "barge", "port", "charterparty",
            "maritime lien", "arrest of vessel", "salvage", "bill of lading", "crew wages",
            "admiralty suits", "admiralty jurisdiction", "merchant shipping act",
        ],
        acts: &["Admiralty Act", "Merchant Shipping Act", "Major Port Trusts Act", "Bills of Lading Act"],
    },
    TopicRule {
        topic: "Arbitration & Conciliation",
        keywords: &[
            "arbitration", "arbitrator", "arbitral tribunal", "award", "section 9", "section 11",
            "section 34", "section 37", "arbitral award", "interim measures", "seat of arbitration",
            "venue of arbitration", "commercial dispute",
        ],
        acts: &["Arbitration and Conciliation Act", "Arbitration Act"],
    },
    TopicRule {
        topic: "Insolvency & Bankruptcy (IBC)",
        keywords: &[
            "ibc", "insolvency", "bankruptcy", "corporate debtor", "cirp", "resolution professional",
            "committee of creditors", "coc", "liquidation", "moratorium", "section 7", "section 9",
            "nclt", "nclat", "operational creditor", "financial creditor", "resolution plan",
        ],
        acts: &["Insolvency and Bankruptcy Code", "Companies Act"],
    },
    TopicRule {
        topic: "Constitutional & Administrative Law",
        keywords: &[
            "constitution", "fundamental rights", "article 14", "article 19", "article 21",
            "article 32", "article 226", "writ petition", "mandamus", "certiorari", "habeas corpus",
            "ultra vires", "doctrine of basic structure", "judicial review", "natural justice",
            "audi alteram partem",
        ],
        acts: &["Constitution of India"],
    },
    TopicRule {
        topic: "Criminal Law & Procedure",
        keywords: &[
            "ipc", "crpc", "bns", "bnss", "bsa", "penal code", "bail", "anticipatory bail",
            "section 302", "section 420", "section 498a", "section 138", "ni act", "cheque bounce",
            "cognizable", "fir", "charge sheet", "accused", "conviction", "acquittal",
            "quashing", "section 482", "ndps", "pmla", "prevention of corruption",
        ],
        acts: &[
            "Indian Penal Code", "Code of Criminal Procedure", "Negotiable Instruments Act",
            "Narcotic Drugs and Psychotropic Substances Act", "Prevention of Corruption Act",
            "Prevention of Money Laundering Act", "Bharatiya Nyaya Sanhita", "Bhartiya Nyaya Sanhita",
            "Bharatiya Nagarik Suraksha Sanhita", "Bharatiya Sakshya Adhiniyam", "Indian Evidence Act",
        ],
    },
    TopicRule {
        topic: "Corporate & Company Law",
        keywords: &[
            "companies act", "board of directors", "shareholder", "winding up", "merger",
            "amalgamation", "oppression and mismanagement", "corporate veil", "roc", "debenture",
            "shares", "annual general meeting",
        ],
        acts: &["Companies Act", "Securities and Exchange Board of India Act", "SEBI Regulations"],
    },
    TopicRule {
        topic: "Taxation (Direct & Indirect)",
        keywords: &[
            "income tax", "assessing officer", "section 148", "section 147", "reassessment",
            "gst", "central excise", "customs act", "vat", "sales tax", "escapement of income",
            "itact", "tax exemption", "revenue", "capital gains",
        ],
        acts: &["Income Tax Act", "Central Goods and Services Tax Act", "Customs Act", "Central Excise Act"],
    },
    TopicRule {
        topic: "Civil Procedure & Property Law",
        keywords: &[
            "cpc", "order vii rule 11", "order xxxix", "temporary injunction", "specific performance",
            "transfer of property", "adverse possession", "easement", "partition suit", "mesne profits",
            "res judicata", "execution petition", "declaratory relief",
        ],
        acts: &["Code of Civil Procedure", "Transfer of Property Act", "Specific Relief Act", "Limitation Act"],
    },
    TopicRule {
        topic: "Labour & Employment Law",
        keywords: &[
            "workman", "industrial dispute", "termination", "retrenchment", "gratuity", "provident fund",
            "reinstatement", "back wages", "labour court", "industrial tribunal", "domestic enquiry",
        ],
        acts: &["Industrial Disputes Act", "Payment of Gratuity Act", "Employees Provident Funds Act", "Factories Act"],
    },
    TopicRule {
        topic: "Intellectual Property Law",
        keywords: &[
            "trademark", "copyright", "patent", "design infringement", "passing off", "deceptive similarity",
            "prior user", "patentability", "license agreement", "trade dress",
        ],
        acts: &["Trade Marks Act", "Copyright Act", "Patents Act", "Designs Act"],
    },
];

const DEFAULT_STOPWORDS: &[&str] = &[
    "the", "and", "of", "in", "to", "for", "a", "an", "is", "that", "it", "on", "by",
    "this", "with", "as", "or", "at", "from", "be", "are", "was", "were", "shall", "court",
    "held", "order", "applicant", "respondent", "petitioner", "appellant", "counsel",
    "advocate", "matter", "section", "act", "judgment", "page", "suit", "versus", "vs",
    "not", "has", "had", "have", "his", "her", "their", "they", "them", "which", "who",
    "whom", "what", "where", "when", "how", "also", "been", "being", "such", "there",
    "these", "those", "into", "after", "before", "same", "then", "more", "most", "other",
    "some", "only", "about", "above", "under", "between", "through", "during", "out",
    "over", "even", "made", "said", "would", "could", "should", "any", "all", "one", "two",
];

/// A matched legal domain with confidence score and indicators.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegalTopicMatch {
    pub topic: String,
    pub confidence: f64,
    pub matched_keywords: Vec<String>,
    pub matched_acts: Vec<String>,
}

/// Lawyer-ready structured case brief synthesized from [`DocumentData`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaseBrief {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub bench: Option<String>,
    pub judgment_date: Option<String>,
    pub equivalent_citations: Option<String>,
    pub case_type: Option<String>,
    pub case_number: Option<String>,
    pub parties: Option<String>,
    pub primary_topics: Vec<String>,
    pub acts_and_provisions: Vec<String>,
    #[serde(default)]
    pub statutory_equivalents: Vec<String>,
    pub connected_cases_count: usize,
    pub connected_cases: Vec<String>,
    pub representation: Vec<String>,
    pub issues_framed: Vec<String>,
    pub arguments_summary: Vec<HashMap<String, String>>,
    pub ratio_decidendi: Option<String>,
    pub key_findings: Vec<String>,
    pub precedents_relied: Vec<String>,
    pub precedents_distinguished: Vec<String>,
    pub precedents_cited: Vec<String>,
    pub operative_order: Option<String>,
    pub disposition: String,
    pub executive_summary: String,
    #[serde(default)]
    pub good_law_signal: Option<String>,
    #[serde(default)]
    pub shepard_warning: Option<String>,
    #[serde(default)]
    pub grounded_synthesis: Option<crate::llm::GroundedSynthesis>,
}

/// Chunk of judgment text ready for dense embedding and vector storage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorpusChunk {
    pub chunk_id: String,
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub judgment_date: Option<String>,
    pub section_name: String,
    pub chunk_index: usize,
    pub text: String,
    pub metadata: serde_json::Value,
}

/// Similarity match result: `(document, score, shared_terms)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarityMatch {
    pub doc_id: String,
    pub title: String,
    pub court: Option<String>,
    pub judgment_date: Option<String>,
    pub score: f64,
    pub shared_terms: Vec<String>,
}

/// Offline legal research engine with deterministic NLP heuristics.
pub struct LegalResearchEngine {
    stopwords: HashSet<String>,
}

impl Default for LegalResearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LegalResearchEngine {
    pub fn new() -> Self {
        Self {
            stopwords: DEFAULT_STOPWORDS.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Classify a judgment into Indian legal domains with confidence scores.
    pub fn classify_topics(&self, doc: &DocumentData) -> Vec<LegalTopicMatch> {
        let full_text = format!(
            "{} {} {} {} {}",
            doc.title,
            doc.court.as_deref().unwrap_or(""),
            doc.acts.join(" "),
            doc.sections.join(" "),
            doc.clean_text
        )
        .to_lowercase();

        let mut results = Vec::new();
        for rule in LEGAL_TOPIC_RULES {
            let mut matched_kws = Vec::new();
            let mut matched_acts = Vec::new();
            let mut score = 0.0f64;

            for &act in rule.acts {
                let act_l = act.to_lowercase();
                if doc.acts.iter().any(|a| a.to_lowercase().contains(&act_l)) || full_text.contains(&act_l) {
                    matched_acts.push(act.to_string());
                    score += 3.0;
                }
            }

            for &kw in rule.keywords {
                let pattern = format!(r"\b{}\b", regex::escape(&kw.to_lowercase()));
                if let Ok(re) = Regex::new(&pattern) {
                    let cnt = re.find_iter(&full_text).count();
                    if cnt > 0 {
                        matched_kws.push(kw.to_string());
                        score += ((cnt as f64) * 0.5).min(3.0);
                    }
                }
            }

            if score >= 2.0 {
                let confidence = ((score / 8.0) * 100.0).round() / 100.0;
                results.push(LegalTopicMatch {
                    topic: rule.topic.to_string(),
                    confidence: confidence.min(1.0),
                    matched_keywords: matched_kws.into_iter().take(6).collect(),
                    matched_acts,
                });
            }
        }

        results.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        results
    }

    /// Synthesize a lawyer-ready [`CaseBrief`] from [`DocumentData`].
    pub fn generate_case_brief(&self, doc: &DocumentData) -> CaseBrief {
        let topics = self.classify_topics(doc);
        let primary_topics: Vec<String> = topics.iter().take(3).map(|t| t.topic.clone()).collect();

        let mut relied = Vec::new();
        let mut distinguished = Vec::new();
        let mut cited = Vec::new();

        for p in &doc.precedents_analyzed {
            let base = match (&p.case_name, &p.citation) {
                (Some(n), Some(c)) => format!("{} {}", n, c),
                (Some(n), None) => n.clone(),
                (None, Some(c)) => c.clone(),
                (None, None) => format!("Doc #{}", p.doc_id.as_deref().unwrap_or("?")),
            };
            match p.treatment.as_deref() {
                Some("relied upon") => relied.push(base),
                Some(t @ ("distinguished" | "overruled" | "doubted")) => {
                    distinguished.push(format!("{} ({})", base, t))
                }
                _ => cited.push(base),
            }
        }

        let mut provisions = doc.acts.clone();
        for s in doc.sections.iter().take(8) {
            provisions.push(format!("Section {}", s));
        }

        let (ratio, key_findings) = extract_ratio_and_findings(&doc.clean_text);
        let exec_summary = compose_executive_summary(doc, &primary_topics, ratio.as_deref());

        let arguments_summary = doc
            .arguments
            .iter()
            .map(|a| {
                let mut m = HashMap::new();
                m.insert("counsel_or_party".to_string(), a.party_or_counsel.clone());
                m.insert("submission".to_string(), a.arguments.clone());
                m
            })
            .collect();

        let statutory_equivalents = crate::statute_mapper::map_document_provisions(
            &doc.acts,
            &doc.sections,
            &format!("{} {}", doc.title, doc.clean_text),
        );

        CaseBrief {
            doc_id: doc.doc_id.clone(),
            title: doc.title.clone(),
            court: doc.court.clone(),
            bench: doc.bench.clone(),
            judgment_date: doc.judgment_date.clone(),
            equivalent_citations: doc.citations.clone(),
            case_type: doc.case_type.clone(),
            case_number: doc.case_number.clone(),
            parties: doc.parties.clone(),
            primary_topics,
            acts_and_provisions: provisions,
            statutory_equivalents,
            connected_cases_count: doc.connected_cases.len(),
            connected_cases: doc.connected_cases.iter().take(10).cloned().collect(),
            representation: doc.advocates.iter().take(8).cloned().collect(),
            issues_framed: doc.issues.clone(),
            arguments_summary,
            ratio_decidendi: ratio,
            key_findings,
            precedents_relied: relied.into_iter().take(8).collect(),
            precedents_distinguished: distinguished.into_iter().take(8).collect(),
            precedents_cited: cited.into_iter().take(10).collect(),
            operative_order: doc.operative_order.clone().or_else(|| doc.conclusion.clone()),
            disposition: doc.outcome.clone().unwrap_or_else(|| "Decided / Disposed".to_string()),
            executive_summary: exec_summary,
            good_law_signal: None,
            shepard_warning: None,
            grounded_synthesis: None,
        }
    }

    /// Generate a [`CaseBrief`] enriched with a Shepardizing good-law signal and warning.
    pub fn generate_case_brief_with_shepard(
        &self,
        doc: &DocumentData,
        shepard: Option<&crate::shepard::ShepardReport>,
    ) -> CaseBrief {
        let mut brief = self.generate_case_brief(doc);
        if let Some(rep) = shepard {
            brief.good_law_signal = Some(rep.signal.badge().to_string());
            brief.shepard_warning = rep.authoritative_warning.clone();
        }
        brief
    }

    /// Split a judgment into a headnote chunk plus overlapping body chunks for vector indexing.
    pub fn chunk_document_for_embeddings(
        &self,
        doc: &DocumentData,
        max_chunk_chars: usize,
        overlap_chars: usize,
    ) -> Vec<CorpusChunk> {
        let mut chunks = Vec::new();
        let mut chunk_idx = 0usize;
        let max_chars = max_chunk_chars.max(100);
        let overlap = overlap_chars.min(max_chars / 2);

        let headnote = format!(
            "Case: {}\nCourt: {}\nBench: {}\nDate: {}\nCitations: {}\nActs: {}\nOutcome: {}\nOperative Order: {}",
            doc.title,
            doc.court.as_deref().unwrap_or("N/A"),
            doc.bench.as_deref().unwrap_or("N/A"),
            doc.judgment_date.as_deref().unwrap_or("N/A"),
            doc.citations.as_deref().unwrap_or("N/A"),
            if doc.acts.is_empty() { "None".to_string() } else { doc.acts.join(", ") },
            doc.outcome.as_deref().unwrap_or("N/A"),
            doc.operative_order.as_deref().unwrap_or("N/A"),
        );

        chunks.push(CorpusChunk {
            chunk_id: format!("{}_meta", doc.doc_id),
            doc_id: doc.doc_id.clone(),
            title: doc.title.clone(),
            court: doc.court.clone(),
            judgment_date: doc.judgment_date_iso.clone().or_else(|| doc.judgment_date.clone()),
            section_name: "Metadata & Headnote".to_string(),
            chunk_index: chunk_idx,
            text: headnote,
            metadata: serde_json::json!({
                "type": "headnote",
                "acts": doc.acts,
                "court": doc.court,
            }),
        });
        chunk_idx += 1;

        let section_headers = ["ORDER", "P.C.", "ISSUES", "HELD", "BACKGROUND", "ARGUMENTS"];
        let mut current = String::new();
        let mut current_section = "Judgment Body".to_string();

        for p in doc.clean_text.split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
            let p_upper = p.to_uppercase();
            if p.chars().count() < 80 && section_headers.iter().any(|h| p_upper.starts_with(h)) {
                current_section = p.to_string();
            }

            let added_len = current.chars().count() + p.chars().count() + 2;
            if added_len <= max_chars {
                if current.is_empty() {
                    current = p.to_string();
                } else {
                    current.push_str("\n\n");
                    current.push_str(p);
                }
            } else {
                if !current.is_empty() {
                    chunks.push(CorpusChunk {
                        chunk_id: format!("{}_chunk_{}", doc.doc_id, chunk_idx),
                        doc_id: doc.doc_id.clone(),
                        title: doc.title.clone(),
                        court: doc.court.clone(),
                        judgment_date: doc.judgment_date_iso.clone().or_else(|| doc.judgment_date.clone()),
                        section_name: current_section.clone(),
                        chunk_index: chunk_idx,
                        text: current.clone(),
                        metadata: serde_json::json!({
                            "type": "body",
                            "section": current_section,
                        }),
                    });
                    chunk_idx += 1;

                    let tail: String = {
                        let chars: Vec<char> = current.chars().collect();
                        if chars.len() > overlap && overlap > 0 {
                            chars[chars.len() - overlap..].iter().collect()
                        } else {
                            String::new()
                        }
                    };
                    if tail.is_empty() {
                        current = p.to_string();
                    } else {
                        current = format!("{}\n\n{}", tail.trim(), p);
                    }
                } else {
                    // Single paragraph larger than max_chars: slice cleanly into windows
                    let chars: Vec<char> = p.chars().collect();
                    let mut start = 0usize;
                    while start < chars.len() {
                        let end = (start + max_chars).min(chars.len());
                        let slice: String = chars[start..end].iter().collect();
                        chunks.push(CorpusChunk {
                            chunk_id: format!("{}_chunk_{}", doc.doc_id, chunk_idx),
                            doc_id: doc.doc_id.clone(),
                            title: doc.title.clone(),
                            court: doc.court.clone(),
                            judgment_date: doc.judgment_date_iso.clone().or_else(|| doc.judgment_date.clone()),
                            section_name: current_section.clone(),
                            chunk_index: chunk_idx,
                            text: slice,
                            metadata: serde_json::json!({
                                "type": "body",
                                "section": current_section,
                            }),
                        });
                        chunk_idx += 1;
                        if end == chars.len() {
                            break;
                        }
                        start = end.saturating_sub(overlap);
                    }
                    current.clear();
                }
            }
        }

        if !current.is_empty() {
            chunks.push(CorpusChunk {
                chunk_id: format!("{}_chunk_{}", doc.doc_id, chunk_idx),
                doc_id: doc.doc_id.clone(),
                title: doc.title.clone(),
                court: doc.court.clone(),
                judgment_date: doc.judgment_date_iso.clone().or_else(|| doc.judgment_date.clone()),
                section_name: current_section.clone(),
                chunk_index: chunk_idx,
                text: current,
                metadata: serde_json::json!({
                    "type": "body",
                    "section": current_section,
                }),
            });
        }

        chunks
    }

    /// Find conceptually similar judgments using smoothed log-TF × IDF cosine similarity.
    pub fn compute_document_similarity(
        &self,
        target_doc: &DocumentData,
        candidate_docs: &[DocumentData],
        top_k: usize,
    ) -> Vec<SimilarityMatch> {
        let target_tokens = self.tokenize(&target_doc.clean_text);
        if target_tokens.is_empty() {
            return Vec::new();
        }

        let mut filtered: Vec<(&DocumentData, HashMap<String, usize>)> = Vec::new();
        for cand in candidate_docs {
            if cand.doc_id == target_doc.doc_id {
                continue;
            }
            let toks = self.tokenize(&cand.clean_text);
            if !toks.is_empty() {
                filtered.push((cand, count_tokens(toks)));
            }
        }
        if filtered.is_empty() {
            return Vec::new();
        }

        let target_tf = count_tokens(target_tokens);
        let total_docs = (1 + filtered.len()) as f64;
        let mut df: HashMap<String, usize> = HashMap::new();
        for term in target_tf.keys() {
            *df.entry(term.clone()).or_insert(0) += 1;
        }
        for (_, cand_tf) in &filtered {
            for term in cand_tf.keys() {
                *df.entry(term.clone()).or_insert(0) += 1;
            }
        }

        let idf: HashMap<&str, f64> = df
            .iter()
            .map(|(k, &v)| (k.as_str(), ((total_docs + 1.0) / (v as f64 + 1.0)).ln() + 1.0))
            .collect();

        let target_weights: HashMap<&str, f64> = target_tf
            .iter()
            .map(|(k, &tf)| (k.as_str(), (1.0 + (tf as f64).ln()) * idf[k.as_str()]))
            .collect();
        let target_norm = target_weights.values().map(|v| v * v).sum::<f64>().sqrt();
        if target_norm == 0.0 {
            return Vec::new();
        }

        let target_acts: HashSet<String> = target_doc.acts.iter().map(|a| a.to_lowercase()).collect();
        let mut matches = Vec::new();

        for (cand, cand_tf) in &filtered {
            let cand_weights: HashMap<&str, f64> = cand_tf
                .iter()
                .map(|(k, &tf)| (k.as_str(), (1.0 + (tf as f64).ln()) * idf[k.as_str()]))
                .collect();
            let cand_norm = cand_weights.values().map(|v| v * v).sum::<f64>().sqrt();
            if cand_norm == 0.0 {
                continue;
            }

            let mut dot = 0.0f64;
            let mut common: Vec<(&str, f64)> = Vec::new();
            for (term, &tw) in &target_weights {
                if let Some(&cw) = cand_weights.get(term) {
                    let prod = tw * cw;
                    dot += prod;
                    common.push((*term, prod));
                }
            }
            if common.is_empty() {
                continue;
            }

            let mut sim = dot / (target_norm * cand_norm);
            if !target_acts.is_empty() && cand.acts.iter().any(|a| target_acts.contains(&a.to_lowercase())) {
                sim *= 1.25;
            }
            if let (Some(tc), Some(cc)) = (&target_doc.court, &cand.court) {
                if tc.eq_ignore_ascii_case(cc) {
                    sim *= 1.1;
                }
            }

            common.sort_by(|a, b| b.1.total_cmp(&a.1));
            let shared_terms: Vec<String> = common.into_iter().take(5).map(|(t, _)| t.to_string()).collect();
            let score = ((sim.min(1.0)) * 1000.0).round() / 1000.0;
            matches.push(SimilarityMatch {
                doc_id: cand.doc_id.clone(),
                title: cand.title.clone(),
                court: cand.court.clone(),
                judgment_date: cand.judgment_date.clone(),
                score,
                shared_terms,
            });
        }

        matches.sort_by(|a, b| b.score.total_cmp(&a.score));
        matches.truncate(top_k);
        matches
    }

    pub fn tokenize(&self, text: &str) -> Vec<String> {
        static WORD_RE: OnceLock<Regex> = OnceLock::new();
        let re = WORD_RE.get_or_init(|| Regex::new(r"\b[a-zA-Z]{3,30}\b").expect("regex"));
        let lower = text.to_lowercase();
        re.find_iter(&lower)
            .map(|m| m.as_str().to_string())
            .filter(|w| !self.stopwords.contains(w))
            .collect()
    }
}

fn count_tokens(tokens: Vec<String>) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for t in tokens {
        *map.entry(t).or_insert(0) += 1;
    }
    map
}

fn extract_ratio_and_findings(text: &str) -> (Option<String>, Vec<String>) {
    static RATIO_RE1: OnceLock<Regex> = OnceLock::new();
    static RATIO_RE2: OnceLock<Regex> = OnceLock::new();
    let r1 = RATIO_RE1.get_or_init(|| {
        Regex::new(
            r"(?i)(?:we\s+hold\s+that|it\s+is\s+held\s+that|we\s+are\s+of\s+the\s+(?:considered\s+)?view\s+that|the\s+settled\s+law\s+is\s+that|the\s+ratio\s+of\s+the\s+judgment\s+is\s+that)\s+([^\.\n]{30,400}\.)",
        )
        .expect("regex")
    });
    let r2 = RATIO_RE2.get_or_init(|| {
        Regex::new(r"(?i)(?:in\s+our\s+considered\s+opinion|we\s+are\s+satisfied\s+that)\s+([^\.\n]{30,400}\.)")
            .expect("regex")
    });

    let mut ratio = None;
    for re in [r1, r2] {
        if let Some(m) = re.find(text) {
            ratio = Some(m.as_str().trim().to_string());
            break;
        }
    }

    static FINDING_RE: OnceLock<Regex> = OnceLock::new();
    let f_re = FINDING_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|\n)\s*(?:\(?\d+\)?|\(?[ivxlcdm]+\)?)\s+([A-Z][^\.\n]{30,300}\.)").expect("regex")
    });
    let mut findings = Vec::new();
    for caps in f_re.captures_iter(text) {
        let f_text = caps.get(1).expect("g1").as_str().trim();
        if !findings.iter().any(|x| x == f_text)
            && !["Page", "IN THE", "CORAM", "DATE"]
                .iter()
                .any(|p| f_text.starts_with(p))
        {
            findings.push(f_text.to_string());
            if findings.len() >= 5 {
                break;
            }
        }
    }

    (ratio, findings)
}

fn compose_executive_summary(doc: &DocumentData, topics: &[String], ratio: Option<&str>) -> String {
    let mut parts = Vec::new();
    let court_str = doc
        .court
        .as_deref()
        .map(|c| format!(" of the {}", c))
        .unwrap_or_default();
    let bench_str = doc
        .bench
        .as_deref()
        .map(|b| format!(" before {}", b))
        .unwrap_or_default();
    let date_str = doc
        .judgment_date
        .as_deref()
        .map(|d| format!(" on {}", d))
        .unwrap_or_default();
    let topic_str = if topics.is_empty() {
        String::new()
    } else {
        format!(" in the domain of {}", topics.join(", "))
    };

    parts.push(format!(
        "This is a judgment/order{}{}{}{}.",
        court_str, bench_str, date_str, topic_str
    ));
    if let Some(ref p) = doc.parties {
        parts.push(format!("Parties involved: {}.", p));
    }
    if let Some(first_issue) = doc.issues.first() {
        parts.push(format!("Primary issue(s) considered: {}", first_issue));
    }
    if let Some(r) = ratio {
        parts.push(format!("Key holding / ratio: {}", r));
    } else if let Some(ref op) = doc.operative_order {
        parts.push(format!("Operative direction: {}", op));
    } else if let Some(ref o) = doc.outcome {
        parts.push(format!("Final outcome: {}.", o));
    }
    if !doc.connected_cases.is_empty() {
        parts.push(format!(
            "Pertains to {} connected/tagged matter(s).",
            doc.connected_cases.len()
        ));
    }
    parts.join(" ")
}
