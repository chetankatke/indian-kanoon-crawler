"""AI-assisted legal research, case briefing, topic classification, and citation graph analysis."""

import re
import json
import logging
import math
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Set, Tuple
from pydantic import BaseModel, Field

from .doc_parser import DocumentData, PrecedentItem, ArgumentItem

logger = logging.getLogger(__name__)


# ----------------------------------------------------------------------
# Legal Topic & Domain Taxonomy
# ----------------------------------------------------------------------
LEGAL_TOPIC_RULES: Dict[str, Dict[str, Any]] = {
    "Admiralty & Maritime Law": {
        "keywords": [
            "admiralty", "vessel", "ship", "cargo", "imo", "barge", "port", "charterparty",
            "maritime lien", "arrest of vessel", "salvage", "bill of lading", "crew wages",
            "admiralty suits", "admiralty jurisdiction", "merchant shipping act",
        ],
        "acts": ["Admiralty Act", "Merchant Shipping Act", "Major Port Trusts Act", "Bills of Lading Act"],
    },
    "Arbitration & Conciliation": {
        "keywords": [
            "arbitration", "arbitrator", "arbitral tribunal", "award", "section 9", "section 11",
            "section 34", "section 37", "arbitral award", "interim measures", "seat of arbitration",
            "venue of arbitration", "commercial dispute",
        ],
        "acts": ["Arbitration and Conciliation Act", "Arbitration Act"],
    },
    "Insolvency & Bankruptcy (IBC)": {
        "keywords": [
            "ibc", "insolvency", "bankruptcy", "corporate debtor", "cirp", "resolution professional",
            "committee of creditors", "coc", "liquidation", "moratorium", "section 7", "section 9",
            "nclt", "nclat", "operational creditor", "financial creditor", "resolution plan",
        ],
        "acts": ["Insolvency and Bankruptcy Code", "Companies Act"],
    },
    "Constitutional & Administrative Law": {
        "keywords": [
            "constitution", "fundamental rights", "article 14", "article 19", "article 21",
            "article 32", "article 226", "writ petition", "mandamus", "certiorari", "habeas corpus",
            "ultra vires", "doctrine of basic structure", "judicial review", "natural justice",
            "audi alteram partem",
        ],
        "acts": ["Constitution of India"],
    },
    "Criminal Law & Procedure": {
        "keywords": [
            "ipc", "crpc", "penal code", "bail", "anticipatory bail", "section 302", "section 420",
            "section 498a", "section 138", "ni act", "cheque bounce", "cognizable", "fir",
            "charge sheet", "accused", "conviction", "acquittal", "quashing", "section 482",
            "ndps", "pmla", "prevention of corruption",
        ],
        "acts": [
            "Indian Penal Code", "Code of Criminal Procedure", "Negotiable Instruments Act",
            "Narcotic Drugs and Psychotropic Substances Act", "Prevention of Corruption Act",
            "Prevention of Money Laundering Act", "Bhartiya Nyaya Sanhita",
        ],
    },
    "Corporate & Company Law": {
        "keywords": [
            "companies act", "board of directors", "shareholder", "winding up", "merger",
            "amalgamation", "oppression and mismanagement", "corporate veil", "roc", "debenture",
            "shares", "annual general meeting",
        ],
        "acts": ["Companies Act", "Securities and Exchange Board of India Act", "SEBI Regulations"],
    },
    "Taxation (Direct & Indirect)": {
        "keywords": [
            "income tax", "assessing officer", "section 148", "section 147", "reassessment",
            "gst", "central excise", "customs act", "vat", "sales tax", "escapement of income",
            "itact", "tax exemption", "revenue", "capital gains",
        ],
        "acts": ["Income Tax Act", "Central Goods and Services Tax Act", "Customs Act", "Central Excise Act"],
    },
    "Civil Procedure & Property Law": {
        "keywords": [
            "cpc", "order vii rule 11", "order xxxix", "temporary injunction", "specific performance",
            "transfer of property", "adverse possession", "easement", "partition suit", "mesne profits",
            "res judicata", "execution petition", "declaratory relief",
        ],
        "acts": ["Code of Civil Procedure", "Transfer of Property Act", "Specific Relief Act", "Limitation Act"],
    },
    "Labour & Employment Law": {
        "keywords": [
            "workman", "industrial dispute", "termination", "retrenchment", "gratuity", "provident fund",
            "reinstatement", "back wages", "labour court", "industrial tribunal", "domestic enquiry",
        ],
        "acts": ["Industrial Disputes Act", "Payment of Gratuity Act", "Employees Provident Funds Act", "Factories Act"],
    },
    "Intellectual Property Law": {
        "keywords": [
            "trademark", "copyright", "patent", "design infringement", "passing off", "deceptive similarity",
            "prior user", "patentability", "license agreement", "trade dress",
        ],
        "acts": ["Trade Marks Act", "Copyright Act", "Patents Act", "Designs Act"],
    },
}


# ----------------------------------------------------------------------
# Models for AI Research & Case Briefs
# ----------------------------------------------------------------------
class LegalTopicMatch(BaseModel):
    """A matched legal domain/topic with confidence and matched indicators."""
    topic: str
    confidence: float
    matched_keywords: List[str] = Field(default_factory=list)
    matched_acts: List[str] = Field(default_factory=list)


class CaseBrief(BaseModel):
    """A comprehensive, lawyer-grade case brief for quick comprehension and research."""
    doc_id: str
    title: str
    court: Optional[str] = None
    bench: Optional[str] = None
    judgment_date: Optional[str] = None
    equivalent_citations: Optional[str] = None
    case_type: Optional[str] = None
    case_number: Optional[str] = None
    parties: Optional[str] = None
    primary_topics: List[str] = Field(default_factory=list)
    acts_and_provisions: List[str] = Field(default_factory=list)
    connected_cases_count: int = 0
    connected_cases: List[str] = Field(default_factory=list)
    representation: List[str] = Field(default_factory=list)
    issues_framed: List[str] = Field(default_factory=list)
    arguments_summary: List[Dict[str, str]] = Field(default_factory=list)
    ratio_decidendi: Optional[str] = None
    key_findings: List[str] = Field(default_factory=list)
    precedents_relied: List[str] = Field(default_factory=list)
    precedents_distinguished: List[str] = Field(default_factory=list)
    precedents_cited: List[str] = Field(default_factory=list)
    operative_order: Optional[str] = None
    disposition: Optional[str] = None
    executive_summary: str


class CorpusChunk(BaseModel):
    """Chunk of judgment text structured for embedding generation and vector stores."""
    chunk_id: str
    doc_id: str
    title: str
    court: Optional[str] = None
    judgment_date: Optional[str] = None
    section_name: str
    chunk_index: int
    text: str
    metadata: Dict[str, Any] = Field(default_factory=dict)


# ----------------------------------------------------------------------
# AI Legal Research & Briefing Engine
# ----------------------------------------------------------------------
class LegalResearchEngine:
    """Enterprise AI research engine for Indian legal judgments."""

    def __init__(self, stopwords: Optional[Set[str]] = None):
        self.stopwords = stopwords or {
            "the", "and", "of", "in", "to", "for", "a", "an", "is", "that", "it", "on", "by",
            "this", "with", "as", "or", "at", "from", "be", "are", "was", "were", "shall", "court",
            "held", "order", "applicant", "respondent", "petitioner", "appellant", "counsel",
            "advocate", "matter", "section", "act", "judgment", "page", "suit", "versus", "vs",
            "not", "has", "had", "have", "his", "her", "their", "they", "them", "which", "who",
            "whom", "what", "where", "when", "how", "also", "been", "being", "such", "there",
            "these", "those", "into", "after", "before", "same", "then", "more", "most", "other",
            "some", "only", "about", "above", "under", "between", "through", "during", "out",
            "over", "even", "made", "said", "would", "could", "should", "any", "all", "one", "two",
        }

    # 1. Legal Topic Tagging
    def classify_topics(self, doc: DocumentData) -> List[LegalTopicMatch]:
        """Classify a judgment document into legal domains with confidence scores."""
        full_text = f"{doc.title} {doc.court or ''} {' '.join(doc.acts)} {' '.join(doc.sections)} {doc.clean_text}".lower()
        results: List[LegalTopicMatch] = []

        for topic, rules in LEGAL_TOPIC_RULES.items():
            matched_kws = []
            matched_acts = []
            score = 0.0

            # Match acts
            for act in rules["acts"]:
                if any(act.lower() in a.lower() for a in doc.acts) or act.lower() in full_text:
                    matched_acts.append(act)
                    score += 3.0

            # Match keywords
            for kw in rules["keywords"]:
                count = len(re.findall(r"\b" + re.escape(kw.lower()) + r"\b", full_text))
                if count > 0:
                    matched_kws.append(kw)
                    score += min(count * 0.5, 3.0)

            if score >= 2.0:
                confidence = min(1.0, round(score / 8.0, 2))
                results.append(
                    LegalTopicMatch(
                        topic=topic,
                        confidence=confidence,
                        matched_keywords=matched_kws[:6],
                        matched_acts=matched_acts,
                    )
                )

        results.sort(key=lambda x: x.confidence, reverse=True)
        return results

    # 2. Case Brief Generator
    def generate_case_brief(self, doc: DocumentData) -> CaseBrief:
        """Synthesize a complete lawyer-ready Case Brief from DocumentData."""
        topics = self.classify_topics(doc)
        primary_topics = [t.topic for t in topics[:3]]

        # Categorize precedents
        relied: List[str] = []
        distinguished: List[str] = []
        cited: List[str] = []

        for p in doc.precedents_analyzed:
            p_desc = p.case_name or p.citation or f"Doc #{p.doc_id}"
            if p.citation and p.case_name:
                p_desc = f"{p.case_name} {p.citation}"

            if p.treatment == "relied upon":
                relied.append(p_desc)
            elif p.treatment in ("distinguished", "overruled", "doubted"):
                distinguished.append(f"{p_desc} ({p.treatment})")
            else:
                cited.append(p_desc)

        # Provisions
        provisions = list(doc.acts)
        if doc.sections:
            provisions.extend([f"Section {s}" for s in doc.sections[:8]])

        # Key findings & Ratio
        ratio, findings = self._extract_ratio_and_findings(doc)

        # Executive Summary
        exec_summary = self._generate_executive_summary(doc, primary_topics, ratio)

        return CaseBrief(
            doc_id=doc.doc_id,
            title=doc.title,
            court=doc.court,
            bench=doc.bench,
            judgment_date=doc.judgment_date,
            equivalent_citations=doc.citations,
            case_type=doc.case_type,
            case_number=doc.case_number,
            parties=doc.parties,
            primary_topics=primary_topics,
            acts_and_provisions=provisions,
            connected_cases_count=len(doc.connected_cases),
            connected_cases=doc.connected_cases[:10],
            representation=doc.advocates[:8],
            issues_framed=doc.issues,
            arguments_summary=[{"counsel_or_party": a.party_or_counsel, "submission": a.arguments} for a in doc.arguments],
            ratio_decidendi=ratio,
            key_findings=findings,
            precedents_relied=relied[:8],
            precedents_distinguished=distinguished[:8],
            precedents_cited=cited[:10],
            operative_order=doc.operative_order or doc.conclusion,
            disposition=doc.outcome or "Decided / Disposed",
            executive_summary=exec_summary,
        )

    def _extract_ratio_and_findings(self, doc: DocumentData) -> Tuple[Optional[str], List[str]]:
        """Extract key findings and core judicial ratio decidendi."""
        findings: List[str] = []
        ratio: Optional[str] = None

        text = doc.clean_text
        # Look for ratio indicators
        ratio_patterns = [
            r"(?:we\s+hold\s+that|it\s+is\s+held\s+that|we\s+are\s+of\s+the\s+(?:considered\s+)?view\s+that|the\s+settled\s+law\s+is\s+that|the\s+ratio\s+of\s+the\s+judgment\s+is\s+that)\s+([^\.\n]{30,400}\.)",
            r"(?:in\s+our\s+considered\s+opinion|we\s+are\s+satisfied\s+that)\s+([^\.\n]{30,400}\.)",
        ]

        for pat in ratio_patterns:
            m = re.search(pat, text, flags=re.IGNORECASE)
            if m:
                ratio = m.group(0).strip()
                break

        # Look for numbered or bulleted findings / directions
        finding_matches = re.finditer(r"(?:^|\n)\s*(?:\(?\d+\)?|\(?[ivxlcdm]+\)?)\s+([A-Z][^\.\n]{30,300}\.)", text)
        for m in finding_matches:
            f_text = m.group(1).strip()
            if f_text and f_text not in findings and not any(f_text.startswith(x) for x in ("Page", "IN THE", "CORAM", "DATE")):
                findings.append(f_text)
                if len(findings) >= 5:
                    break

        return ratio, findings

    def _generate_executive_summary(self, doc: DocumentData, topics: List[str], ratio: Optional[str]) -> str:
        """Compose a high-level executive summary for lawyers."""
        parts = []
        topic_str = f" in the domain of {', '.join(topics)}" if topics else ""
        bench_str = f" before {doc.bench}" if doc.bench else ""
        court_str = f" of the {doc.court}" if doc.court else ""
        date_str = f" on {doc.judgment_date}" if doc.judgment_date else ""

        parts.append(f"This is a judgment/order{court_str}{bench_str}{date_str}{topic_str}.")

        if doc.parties:
            parts.append(f"Parties involved: {doc.parties}.")

        if doc.issues:
            parts.append(f"Primary issue(s) considered: {doc.issues[0]}")

        if ratio:
            parts.append(f"Key holding / ratio: {ratio}")
        elif doc.operative_order:
            parts.append(f"Operative direction: {doc.operative_order}")
        elif doc.outcome:
            parts.append(f"Final outcome: {doc.outcome}.")

        if doc.connected_cases:
            parts.append(f"Pertains to {len(doc.connected_cases)} connected/tagged matter(s).")

        return " ".join(parts)

    # 3. Chunking for Semantic Embeddings
    def chunk_document_for_embeddings(
        self,
        doc: DocumentData,
        max_chunk_chars: int = 1200,
        overlap_chars: int = 200,
    ) -> List[CorpusChunk]:
        """Split judgment document into structured chunks for vector database embeddings."""
        chunks: List[CorpusChunk] = []
        chunk_idx = 0

        # Chunk 1: Metadata & Headnote Summary
        headnote_text = (
            f"Case: {doc.title}\n"
            f"Court: {doc.court or 'N/A'}\n"
            f"Bench: {doc.bench or 'N/A'}\n"
            f"Date: {doc.judgment_date or 'N/A'}\n"
            f"Citations: {doc.citations or 'N/A'}\n"
            f"Acts: {', '.join(doc.acts) if doc.acts else 'None'}\n"
            f"Outcome: {doc.outcome or 'N/A'}\n"
            f"Operative Order: {doc.operative_order or 'N/A'}\n"
        )
        chunks.append(
            CorpusChunk(
                chunk_id=f"{doc.doc_id}_meta",
                doc_id=doc.doc_id,
                title=doc.title,
                court=doc.court,
                judgment_date=doc.judgment_date_iso or doc.judgment_date,
                section_name="Metadata & Headnote",
                chunk_index=chunk_idx,
                text=headnote_text.strip(),
                metadata={"type": "headnote", "acts": doc.acts, "court": doc.court},
            )
        )
        chunk_idx += 1

        # Chunk 2..N: Paragraph Chunks with Overlap
        paragraphs = [p.strip() for p in doc.clean_text.split("\n\n") if p.strip()]
        current_chunk = ""
        current_section = "Judgment Body"

        for p in paragraphs:
            # Check for section header
            if len(p) < 80 and any(p.upper().startswith(h) for h in ("ORDER", "P.C.", "ISSUES", "HELD", "BACKGROUND", "ARGUMENTS")):
                current_section = p.strip()

            if len(current_chunk) + len(p) + 2 <= max_chunk_chars:
                current_chunk = f"{current_chunk}\n\n{p}".strip()
            else:
                if current_chunk:
                    chunks.append(
                        CorpusChunk(
                            chunk_id=f"{doc.doc_id}_chunk_{chunk_idx}",
                            doc_id=doc.doc_id,
                            title=doc.title,
                            court=doc.court,
                            judgment_date=doc.judgment_date_iso or doc.judgment_date,
                            section_name=current_section,
                            chunk_index=chunk_idx,
                            text=current_chunk,
                            metadata={"type": "body", "section": current_section},
                        )
                    )
                    chunk_idx += 1
                    # Keep overlap
                    overlap_text = current_chunk[-overlap_chars:] if len(current_chunk) > overlap_chars else ""
                    current_chunk = f"{overlap_text}\n\n{p}".strip()
                else:
                    current_chunk = p

        if current_chunk:
            chunks.append(
                CorpusChunk(
                    chunk_id=f"{doc.doc_id}_chunk_{chunk_idx}",
                    doc_id=doc.doc_id,
                    title=doc.title,
                    court=doc.court,
                    judgment_date=doc.judgment_date_iso or doc.judgment_date,
                    section_name=current_section,
                    chunk_index=chunk_idx,
                    text=current_chunk,
                    metadata={"type": "body", "section": current_section},
                )
            )

        return chunks

    # 4. TF-IDF / Token-Weighted Similarity Engine
    def compute_document_similarity(
        self,
        target_doc: DocumentData,
        candidate_docs: List[DocumentData],
        top_k: int = 10,
    ) -> List[Tuple[DocumentData, float, List[str]]]:
        """Find conceptually similar judgments using token-weighted BM25/cosine overlap."""
        target_tokens = self._tokenize(target_doc.clean_text)
        if not target_tokens:
            return []

        target_counter = Counter(target_tokens)
        target_norm = math.sqrt(sum(c * c for c in target_counter.values()))
        if target_norm == 0:
            return []

        scores: List[Tuple[DocumentData, float, List[str]]] = []

        for candidate in candidate_docs:
            if candidate.doc_id == target_doc.doc_id:
                continue

            cand_tokens = self._tokenize(candidate.clean_text)
            if not cand_tokens:
                continue

            cand_counter = Counter(cand_tokens)
            cand_norm = math.sqrt(sum(c * c for c in cand_counter.values()))
            if cand_norm == 0:
                continue

            common_words = set(target_counter.keys()) & set(cand_counter.keys())
            dot_product = sum(target_counter[w] * cand_counter[w] for w in common_words)
            similarity = dot_product / (target_norm * cand_norm)

            # Boost for shared acts or shared court
            if any(a in candidate.acts for a in target_doc.acts if a):
                similarity *= 1.25
            if target_doc.court and candidate.court and target_doc.court.lower() == candidate.court.lower():
                similarity *= 1.1

            # Top shared substantive terms
            shared_terms = sorted(common_words, key=lambda w: target_counter[w] + cand_counter[w], reverse=True)[:5]

            scores.append((candidate, round(min(similarity, 1.0), 3), shared_terms))

        scores.sort(key=lambda x: x[1], reverse=True)
        return scores[:top_k]

    def _tokenize(self, text: str) -> List[str]:
        """Tokenize text into lowercase substantive words."""
        words = re.findall(r"\b[a-zA-Z]{3,30}\b", text.lower())
        return [w for w in words if w not in self.stopwords]
