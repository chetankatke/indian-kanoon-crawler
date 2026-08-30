"""Document parser and PDF downloader for Indian Kanoon."""

import logging
import re
from datetime import datetime
from pathlib import Path
from typing import Any, Dict, List, Optional
from urllib.parse import urljoin
from bs4 import BeautifulSoup
from pydantic import BaseModel, Field
from playwright.sync_api import Page, Download

from .browser import BrowserManager

logger = logging.getLogger(__name__)


class PrecedentItem(BaseModel):
    """Information about a case precedent cited or analyzed."""
    case_name: Optional[str] = None
    citation: Optional[str] = None
    doc_id: Optional[str] = None
    url: Optional[str] = None
    treatment: Optional[str] = None  # e.g. 'relied upon', 'distinguished', 'referred', 'cited', 'overruled'
    context: Optional[str] = None


class ArgumentItem(BaseModel):
    """Submissions/arguments by a party or counsel."""
    party_or_counsel: str
    arguments: str


class DocumentData(BaseModel):
    """Structured data extracted from an Indian Kanoon judgment document."""
    doc_id: str
    url: str
    title: str
    court: Optional[str] = None
    case_type: Optional[str] = None
    case_number: Optional[str] = None
    parties: Optional[str] = None
    bench: Optional[str] = None
    citations: Optional[str] = None
    judgment_date: Optional[str] = None
    judgment_date_iso: Optional[str] = None
    cites_count: int = 0
    cited_by_count: int = 0
    acts: List[str] = Field(default_factory=list)
    sections: List[str] = Field(default_factory=list)
    outcome: Optional[str] = None
    conclusion: Optional[str] = None
    operative_order: Optional[str] = None
    issues: List[str] = Field(default_factory=list)
    precedents_analyzed: List[PrecedentItem] = Field(default_factory=list)
    arguments: List[ArgumentItem] = Field(default_factory=list)
    advocates: List[str] = Field(default_factory=list)
    connected_cases: List[str] = Field(default_factory=list)
    clean_text: str
    markdown_text: str
    raw_html: Optional[str] = None
    cited_doc_ids: List[str] = Field(default_factory=list)
    cited_urls: List[str] = Field(default_factory=list)
    pdf_downloaded: bool = False
    pdf_filename: Optional[str] = None


class DocumentParser:
    """Parses Indian Kanoon document page and handles PDF downloading."""

    def __init__(self, browser_mgr: BrowserManager, base_url: str = "https://indiankanoon.org"):
        self.browser_mgr = browser_mgr
        self.base_url = base_url.rstrip("/")

    def parse_html_content(
        self,
        doc_id: str,
        html_content: str,
        save_raw_html: bool = False,
    ) -> DocumentData:
        """Parse raw HTML string directly into structured DocumentData."""
        doc_url = f"{self.base_url}/doc/{doc_id}/"
        soup = BeautifulSoup(html_content, "html.parser")

        # Extract Title
        title_tag = soup.find(["h2", "h1"], class_="doc_title")
        if title_tag:
            title = title_tag.get_text(strip=True)
        else:
            title = soup.title.get_text(strip=True) if soup.title else f"Document {doc_id}"

        # Extract Judgment Date from title e.g. "... on 24 January, 1950"
        date_match = re.search(r"on\s+(\d{1,2}\s+[A-Za-z]+,?\s+\d{4})", title)
        judgment_date = date_match.group(1) if date_match else None

        # Extract Court / Source
        court_tag = soup.find(["h3", "div"], class_="docsource_main")
        court = court_tag.get_text(strip=True) if court_tag else None
        if not court:
            court_h3 = soup.find("h3")
            if court_h3 and ("court" in court_h3.get_text().lower() or "tribunal" in court_h3.get_text().lower()):
                court = court_h3.get_text(strip=True)

        case_type, case_number = self._extract_case_type_number(title, soup)
        parties = self._extract_parties(title)

        # Extract Bench
        bench_tag = soup.find(["h3", "div"], class_="doc_bench")
        bench = None
        if bench_tag:
            bench_text = bench_tag.get_text(strip=True)
            bench = re.sub(r"^Bench:\s*", "", bench_text, flags=re.IGNORECASE)
        if not bench:
            bench_match = re.search(r"CORAM\s*:\s*([^,\n]+(?:,[^,\n]+)?)", soup.get_text(), flags=re.IGNORECASE)
            if bench_match:
                bench = bench_match.group(1).strip()

        # Extract Equivalent Citations
        citations_tag = soup.find(["h3", "div"], class_="doc_citations")
        citations = None
        if citations_tag:
            cit_text = citations_tag.get_text(strip=True)
            citations = re.sub(r"^Equivalent citations:\s*", "", cit_text, flags=re.IGNORECASE)

        # Extract Cites / Cited by count
        cites_count = 0
        cited_by_count = 0
        covers = soup.find(["div", "span"], class_=["covers", "citetop"])
        if covers:
            c_match = re.search(r"Cites\s*(\d+)", covers.get_text())
            if c_match:
                cites_count = int(c_match.group(1))
            cb_match = re.search(r"Cited\s*by\s*(\d+)", covers.get_text())
            if cb_match:
                cited_by_count = int(cb_match.group(1))

        # Extract Main Judgment Text and Markdown
        judgments_div = soup.find("div", class_="judgments") or soup.find("article", class_="middle_column") or soup.find("main")
        target_container = judgments_div if judgments_div else soup
        clean_text, markdown_text = self._extract_judgment_text(target_container)
        cited_doc_ids, cited_urls = self._extract_cited_links(soup)

        acts, sections = self._extract_acts_and_sections(soup, title, clean_text)
        outcome, conclusion, operative_order = self._extract_conclusion_and_operative_order(soup, clean_text)
        issues = self._extract_issues(soup, clean_text)
        precedents_analyzed = self._extract_precedent_analysis(soup, clean_text)
        arguments = self._extract_arguments(soup, clean_text)
        advocates = self._extract_advocates(soup, clean_text)
        connected_cases = self._extract_connected_cases(soup, clean_text)
        judgment_date_iso = self._normalize_date(judgment_date)

        cleaned_html = self._build_clean_html(
            soup=soup,
            title=title,
            court=court,
            bench=bench,
            citations=citations,
            judgment_date=judgment_date,
            judgments_div=target_container,
            issues=issues,
            conclusion=conclusion,
            operative_order=operative_order,
            precedents=precedents_analyzed,
            arguments=arguments,
            advocates=advocates,
            connected_cases=connected_cases,
        )

        return DocumentData(
            doc_id=doc_id,
            url=doc_url,
            title=title,
            court=court,
            case_type=case_type,
            case_number=case_number,
            parties=parties,
            bench=bench,
            citations=citations,
            judgment_date=judgment_date,
            judgment_date_iso=judgment_date_iso,
            cites_count=cites_count,
            cited_by_count=cited_by_count,
            acts=acts,
            sections=sections,
            outcome=outcome,
            conclusion=conclusion,
            operative_order=operative_order,
            issues=issues,
            precedents_analyzed=precedents_analyzed,
            arguments=arguments,
            advocates=advocates,
            connected_cases=connected_cases,
            clean_text=clean_text,
            markdown_text=markdown_text,
            raw_html=cleaned_html if save_raw_html else None,
            cited_doc_ids=cited_doc_ids,
            cited_urls=cited_urls,
            pdf_downloaded=False,
            pdf_filename=None,
        )

    def fetch_and_parse_document(
        self,
        doc_id: str,
        download_pdf: bool = True,
        pdf_save_dir: Optional[Path] = None,
        save_raw_html: bool = False,
        page: Optional[Page] = None,
    ) -> Optional[DocumentData]:
        """Fetch /doc/<doc_id>/, extract structured data, and download PDF if requested."""
        doc_url = f"{self.base_url}/doc/{doc_id}/"

        def _process(pg: Page) -> Optional[DocumentData]:
            if not self.browser_mgr.goto_url(pg, doc_url):
                logger.error("Failed to load document %s", doc_url)
                return None

            html_content = pg.content()
            doc_data = self.parse_html_content(doc_id=doc_id, html_content=html_content, save_raw_html=save_raw_html)

            # PDF Download handling
            if download_pdf and pdf_save_dir:
                pdf_save_dir.mkdir(parents=True, exist_ok=True)
                target_pdf_path = pdf_save_dir / f"{doc_id}.pdf"
                pdf_downloaded = self._download_pdf(pg, doc_id, target_pdf_path)
                if pdf_downloaded:
                    doc_data.pdf_downloaded = True
                    doc_data.pdf_filename = target_pdf_path.name

            return doc_data

        if page:
            return _process(page)
        with self.browser_mgr.page() as pg:
            return _process(pg)

    def _extract_judgment_text(self, container_soup) -> tuple[str, str]:
        """Convert HTML judgments container into clean formatted text and markdown."""
        text_lines: List[str] = []
        md_lines: List[str] = []

        for elem in container_soup.find_all(["h1", "h2", "h3", "h4", "pre", "p", "blockquote"]):
            if "premium-banner" in elem.get("class", []) or "docoptions" in elem.get("class", []):
                continue

            tag_name = elem.name.lower()
            elem_text = elem.get_text(separator=" ", strip=True)
            if not elem_text:
                continue

            if tag_name in ("h1", "h2"):
                text_lines.append(f"\n{elem_text.upper()}\n")
                md_lines.append(f"\n## {elem_text}\n")
            elif tag_name in ("h3", "h4"):
                text_lines.append(f"\n{elem_text}\n")
                md_lines.append(f"\n### {elem_text}\n")
            elif tag_name == "blockquote":
                text_lines.append(f"    {elem_text}\n")
                md_lines.append(f"> {elem_text}\n")
            elif tag_name == "pre":
                text_lines.append(f"{elem_text}\n")
                md_lines.append(f"```\n{elem_text}\n```\n")
            else:
                text_lines.append(f"{elem_text}\n")
                md_lines.append(f"{elem_text}\n")

        clean_text = "\n".join(text_lines).strip()
        markdown_text = "\n".join(md_lines).strip()
        return clean_text, markdown_text

    @staticmethod
    def _extract_case_type_number(title: str, soup) -> tuple[Optional[str], Optional[str]]:
        """Extract a rough case type and case number from the title or page metadata."""
        text = title or ""
        case_type = None
        case_number = None
        patterns = [
            r"^(.+?)\s+v[\.s]*\s+.+?\s+\(([^)]+)\)",
            r"^(.+?)\s+vs\.?\s+.+?\s+on\s+.+?\s+\(([^)]+)\)",
        ]
        for pattern in patterns:
            m = re.search(pattern, text, flags=re.IGNORECASE)
            if m:
                case_type = m.group(1).strip()
                case_number = m.group(2).strip()
                break
        return case_type, case_number

    @staticmethod
    def _extract_parties(title: str) -> Optional[str]:
        """Extract a concise parties string from the title."""
        if not title:
            return None
        cleaned = re.sub(r"\s+on\s+\d{1,2}\s+[A-Za-z]+,?\s+\d{4}.*$", "", title, flags=re.IGNORECASE)
        cleaned = re.sub(r"\s+\([^)]*\)\s*$", "", cleaned).strip()
        return cleaned or None

    def _extract_acts_and_sections(self, soup, title: str, clean_text: str) -> tuple[List[str], List[str]]:
        """Extract legal acts and section references from the page and judgment text."""
        acts = set()
        sections = set()
        source_text = f"{title or ''} {soup.get_text(' ', strip=True)} {clean_text}"

        act_patterns = [
            r"\b([A-Z][A-Za-z0-9&.,\- ]{2,80}?(?:Act|Code|Rules|Rules,? 19\d{2}|Constitution of India))\b",
        ]
        section_patterns = [
            r"\bsection\s+(\d+[A-Za-z0-9\-\/]*)\b",
            r"\bs\.\s*(\d+[A-Za-z0-9\-\/]*)\b",
            r"\barticle\s+(\d+[A-Za-z0-9\-\/]*)\b",
        ]

        for pattern in act_patterns:
            for match in re.finditer(pattern, source_text, flags=re.IGNORECASE):
                acts.add(match.group(1).strip())

        for pattern in section_patterns:
            for match in re.finditer(pattern, source_text, flags=re.IGNORECASE):
                sections.add(match.group(1).strip())

        return sorted(acts), sorted(sections)

    def _extract_issues(self, soup, clean_text: str) -> List[str]:
        """Extract legal issues / questions of law framed in the judgment."""
        issues: List[str] = []
        seen = set()

        # Check for issue headings and paragraphs
        issue_intro_patterns = [
            r"(?:issues?|questions?|points?)\s+(?:framed|arising|for\s+(?:consideration|determination|decision))\s*[:\-]?\s*(.*?)(?=\n\n|\Z)",
            r"(?:following\s+(?:questions?|issues?|points?)\s+arise.*?[:\-])\s*(.*?)(?=\n\n|\Z)",
            r"(?:substantial\s+questions?\s+of\s+law.*?[:\-])\s*(.*?)(?=\n\n|\Z)",
        ]

        for pattern in issue_intro_patterns:
            for m in re.finditer(pattern, clean_text, flags=re.IGNORECASE | re.DOTALL):
                block = m.group(1).strip()
                # Split by bullet numbers e.g. (1), 1., (i), etc.
                items = re.split(r"(?:\n|^)(?:\(?\d+\)?|\(?[ivxlcdm]+\)?)\s*[\.\:\-]?\s*", block, flags=re.IGNORECASE)
                for item in items:
                    cleaned_item = item.strip()
                    if len(cleaned_item) > 15 and cleaned_item not in seen:
                        seen.add(cleaned_item)
                        issues.append(cleaned_item)

        # Regex for 'Whether ... ?' questions
        whether_pattern = r"(?:^|\n|\.\s+)(Whether\s+[^\.\?\n]{15,400}\?)"
        for m in re.finditer(whether_pattern, clean_text, flags=re.IGNORECASE):
            q = m.group(1).strip()
            if q not in seen:
                seen.add(q)
                issues.append(q)

        return issues

    def _extract_conclusion_and_operative_order(self, soup, clean_text: str) -> tuple[Optional[str], Optional[str], Optional[str]]:
        """Extract operative order, conclusion summary, and disposition outcome."""
        outcome = None
        conclusion = None
        operative_order = None

        text_lower = f"{soup.get_text(' ', strip=True)} {clean_text}".lower()

        # Standard disposition phrases
        disposition_map = {
            "petition allowed": "Petition Allowed",
            "petition dismissed": "Petition Dismissed",
            "appeal allowed": "Appeal Allowed",
            "appeal dismissed": "Appeal Dismissed",
            "petition partly allowed": "Petition Partly Allowed",
            "appeal partly allowed": "Appeal Partly Allowed",
            "writ petition dismissed": "Writ Petition Dismissed",
            "writ petition allowed": "Writ Petition Allowed",
            "application allowed": "Application Allowed",
            "application rejected": "Application Rejected",
            "application dismissed": "Application Dismissed",
            "rule made absolute": "Rule Made Absolute",
            "rule discharged": "Rule Discharged",
            "interim relief granted": "Interim Relief Granted",
            "ad-interim relief granted": "Ad-Interim Relief Granted",
            "stand over": "Adjourned / Stood Over",
            "stood over": "Adjourned / Stood Over",
            "matter is adjourned": "Adjourned",
            "ordered accordingly": "Ordered Accordingly",
        }

        for phrase, label in disposition_map.items():
            if phrase in text_lower:
                outcome = label
                break

        # Check Per Curiam (P.C.) block or Order block
        pc_match = re.search(r"P\.?C\.?\s*:\s*(.*?)(?=\n\s*\([A-Z\s]+\)|\Z)", clean_text, flags=re.IGNORECASE | re.DOTALL)
        if pc_match:
            op_text = pc_match.group(1).strip()
            # Clean trailing associate or page stamps
            op_text = re.sub(r"\s*Page\s+\d+/\d+.*$", "", op_text, flags=re.IGNORECASE | re.DOTALL)
            op_text = re.sub(r"\s*\(\s*ASSOCIATE\s*\).*$", "", op_text, flags=re.IGNORECASE | re.DOTALL).strip()
            if op_text:
                operative_order = op_text

        # If not found via P.C., check blockquote or ORDER headings
        if not operative_order:
            for bq in soup.find_all("blockquote"):
                bq_text = bq.get_text(separator=" ", strip=True)
                bq_text = re.sub(r"Page\s+\d+/\d+.*$", "", bq_text, flags=re.IGNORECASE).strip()
                bq_text = re.sub(r"\(\s*ASSOCIATE\s*\)", "", bq_text, flags=re.IGNORECASE).strip()
                if bq_text and ("stand over" in bq_text.lower() or "order" in bq_text.lower() or "directed" in bq_text.lower()):
                    operative_order = bq_text
                    break

        if not operative_order:
            order_match = re.search(r"(?:ORDER|OPERATIVE ORDER|DIRECTIONS)\s*[:\-]?\s*(.*?)(?=\n\n\n|\Z)", clean_text, flags=re.IGNORECASE | re.DOTALL)
            if order_match:
                operative_order = order_match.group(1).strip()[:1000]

        # Derive conclusion
        if operative_order:
            conclusion = operative_order
        elif outcome:
            conclusion = f"The matter was decided as: {outcome}."

        return outcome, conclusion, operative_order

    @staticmethod
    def _clean_case_name(name: Optional[str]) -> Optional[str]:
        """Clean leading/trailing conjunctions, prepositions, and phrases from case titles."""
        if not name:
            return None
        cleaned = name.strip()
        while True:
            prev = cleaned
            cleaned = re.sub(
                r"^(?:however|also|furthermore|in\s+the\s+case\s+of|in\s+re|the\s+judgment\s+in|the\s+decision\s+in|the\s+ruling\s+in|judgment\s+of|in|per|and|see)\s*,?\s*",
                "",
                cleaned,
                flags=re.IGNORECASE,
            ).strip()
            cleaned = re.sub(
                r"\s+(?:reported\s+in|in|supra|held\s+in|decision\s+in)$",
                "",
                cleaned,
                flags=re.IGNORECASE,
            ).strip()
            if cleaned == prev:
                break
        return cleaned or None

    def _extract_precedent_analysis(self, soup, clean_text: str) -> List[PrecedentItem]:
        """Extract citations, precedents analyzed, and their judicial treatment."""
        precedents: List[PrecedentItem] = []
        name_map: Dict[str, PrecedentItem] = {}
        cite_map: Dict[str, PrecedentItem] = {}

        def _norm_cite(c: str) -> str:
            cleaned = re.sub(r"\s+", " ", c.strip())
            if re.match(r"^\d{4}\)", cleaned):
                cleaned = "(" + cleaned
            elif cleaned.endswith(")") and not cleaned.startswith("("):
                cleaned = "(" + cleaned
            return cleaned

        # 1. Extract from hyperlinked cases in Indian Kanoon HTML
        for a in soup.find_all("a", href=True):
            href = a["href"].strip()
            match = re.search(r"/doc(?:fragment)?/(\d+)/", href)
            if not match:
                continue
            doc_id = match.group(1)
            raw_text = a.get_text(strip=True)
            case_name = self._clean_case_name(raw_text)
            if case_name and len(case_name) > 3:
                parent_text = a.parent.get_text(" ", strip=True) if a.parent else ""
                treatment = self._detect_precedent_treatment(parent_text)
                p_item = PrecedentItem(
                    case_name=case_name,
                    doc_id=doc_id,
                    url=urljoin(self.base_url, href),
                    treatment=treatment,
                    context=parent_text[:300] if parent_text else None,
                )
                precedents.append(p_item)
                name_map[case_name.lower()] = p_item

        # 2. Extract named case + citation pairs in text
        case_with_cite_pat = r"([A-Z][A-Za-z0-9\s,\.\-&]{3,80}?\s+v(?:s)?\.?\s+[A-Z][A-Za-z0-9\s,\.\-&]{3,80}?)\s*[,\[\(]?\s*(\(?\d{4}\)?\s*(?:\(\d+\)|\d+)?\s*(?:SCC|SCR|AIR|Bom\s*CR|DLT|Comp\s*Cas|ILR|SCALE|JT|MLJ|Cri\s*LJ|GLR|Comp\s*LJ)\s*[\(\[]?\d*[\)\]]?\s*\d+)"
        for m in re.finditer(case_with_cite_pat, clean_text):
            case_name = self._clean_case_name(m.group(1))
            raw_cite = _norm_cite(m.group(2))
            start = max(0, m.start() - 100)
            end = min(len(clean_text), m.end() + 100)
            context_snippet = clean_text[start:end].replace("\n", " ").strip()
            treatment = self._detect_precedent_treatment(context_snippet)

            if case_name and case_name.lower() in name_map:
                existing = name_map[case_name.lower()]
                if not existing.citation:
                    existing.citation = raw_cite
                cite_map[raw_cite.lower()] = existing
            else:
                p_item = PrecedentItem(
                    case_name=case_name,
                    citation=raw_cite,
                    treatment=treatment,
                    context=context_snippet,
                )
                precedents.append(p_item)
                if case_name:
                    name_map[case_name.lower()] = p_item
                cite_map[raw_cite.lower()] = p_item

        # 3. Extract standalone standard citations
        standalone_cite_pat = r"(\(?\d{4}\)?\s+(?:\(\d+\)|\d+)?\s*(?:SCC|SCR|AIR\s+[A-Z][a-z]*|Bom\s*CR|DLT|Comp\s*Cas|SCALE|JT)\s+\d+)"
        for m in re.finditer(standalone_cite_pat, clean_text):
            raw_cite = _norm_cite(m.group(1))
            if raw_cite.lower() not in cite_map:
                start = max(0, m.start() - 100)
                end = min(len(clean_text), m.end() + 100)
                context_snippet = clean_text[start:end].replace("\n", " ").strip()
                treatment = self._detect_precedent_treatment(context_snippet)
                p_item = PrecedentItem(
                    citation=raw_cite,
                    treatment=treatment,
                    context=context_snippet,
                )
                precedents.append(p_item)
                cite_map[raw_cite.lower()] = p_item

        return precedents

    @staticmethod
    def _detect_precedent_treatment(text: str) -> str:
        """Detect whether a cited case was relied upon, distinguished, referred, or overruled."""
        t_lower = text.lower()
        if "relied upon" in t_lower or "relying on" in t_lower or "followed" in t_lower:
            return "relied upon"
        if "distinguished" in t_lower or "distinguishable" in t_lower:
            return "distinguished"
        if "overruled" in t_lower or "no longer good law" in t_lower:
            return "overruled"
        if "doubted" in t_lower:
            return "doubted"
        if "referred to" in t_lower or "cited" in t_lower or "in the case of" in t_lower:
            return "referred"
        return "cited"

    def _extract_arguments(self, soup, clean_text: str) -> List[ArgumentItem]:
        """Extract arguments and contentions raised by counsels or parties."""
        arguments: List[ArgumentItem] = []
        arg_patterns = [
            r"((?:Mr\.|Ms\.|Dr\.|learned\s+(?:Senior\s+)?(?:Advocate|Counsel)|counsel\s+for\s+[a-zA-Z\s]+)[^\.\n]{5,100}?(?:submitted|contended|argued|urged|pleaded)\s+that)\s+([^\n]{20,500})",
            r"(On\s+behalf\s+of\s+the\s+(?:Petitioner|Appellant|Respondent|Applicant|Defendant)[^\.\n]{0,80}?(?:it\s+was\s+submitted|it\s+is\s+contended)\s+that)\s+([^\n]{20,500})",
        ]

        for pat in arg_patterns:
            for m in re.finditer(pat, clean_text, flags=re.IGNORECASE):
                party_counsel = m.group(1).strip()
                arg_content = m.group(2).strip()
                arguments.append(
                    ArgumentItem(
                        party_or_counsel=party_counsel,
                        arguments=arg_content,
                    )
                )

        return arguments

    def _extract_advocates(self, soup, clean_text: str) -> List[str]:
        """Extract advocates, senior counsels, amicus curiae, and solicitors from the appearances block."""
        advocates: List[str] = []
        seen = set()

        # Find elements containing advocate and appearance markers
        for p in soup.find_all(["p", "div", "pre"]):
            p_text = p.get_text(separator=" ", strip=True)
            if any(marker in p_text for marker in ("Mr.", "Ms.", "Dr.", "Advocate", "Amicus Curiae", "Liquidator", "i/b", "for Plaintiff", "for Defendant", "for Respondent", "for Appellant", "for Petitioner")):
                # Split entries on semicolons or paragraph ends
                lines = re.split(r";|\n\n", p_text)
                for line in lines:
                    line_clean = re.sub(r"\s+", " ", line).strip().rstrip(";")
                    # Filter out purely judicial or date headers
                    if not line_clean or line_clean.startswith("CORAM") or line_clean.startswith("DATE") or line_clean.startswith("P.C."):
                        continue
                    if any(marker in line_clean for marker in ("Mr.", "Ms.", "Dr.", "Advocate", "Amicus Curiae", "Liquidator", "for Plaintiff", "for Defendant", "for Respondent", "for Appellant", "for Petitioner", "i/b ")):
                        if len(line_clean) > 10 and line_clean not in seen:
                            seen.add(line_clean)
                            advocates.append(line_clean)

        return advocates

    def _extract_connected_cases(self, soup, clean_text: str) -> List[str]:
        """Extract connected suits, notices of motion, and tagged matters."""
        connected: List[str] = []
        seen = set()

        patterns = [
            r"\b((?:CHAMBER SUMMONS|ADMIRALTY SUITS?|COMMERCIAL ADMIRALTY SUITS?|COMMERCIAL SUIT|NOTICE OF MOTION|WRIT PETITION|CIVIL APPEAL|SPECIAL LEAVE PETITION)\s*(?:\([A-Z\s]+\))?\s*(?:LODGING)?\s*(?:NO\.)?\s*\d+\s+OF\s+\d{4}(?:\s+In\s+(?:[A-Z\s]+)?\d+\s+OF\s+\d{4})?)",
        ]

        for pat in patterns:
            for m in re.finditer(pat, clean_text, flags=re.IGNORECASE):
                case_str = re.sub(r"\s+", " ", m.group(1).strip())
                if case_str and case_str not in seen:
                    seen.add(case_str)
                    connected.append(case_str)

        return connected

    @staticmethod
    def _normalize_date(judgment_date: Optional[str]) -> Optional[str]:
        """Normalize a judgment date string into ISO format when possible."""
        if not judgment_date:
            return None
        cleaned = judgment_date.replace(",", "").strip()
        for fmt in ("%d %B %Y", "%d %b %Y", "%Y-%m-%d"):
            try:
                return datetime.strptime(cleaned, fmt).date().isoformat()
            except ValueError:
                continue
        return None

    def _build_clean_html(
        self,
        soup,
        title: str,
        court: Optional[str],
        bench: Optional[str],
        citations: Optional[str],
        judgment_date: Optional[str],
        judgments_div,
        issues: Optional[List[str]] = None,
        conclusion: Optional[str] = None,
        operative_order: Optional[str] = None,
        precedents: Optional[List[PrecedentItem]] = None,
        arguments: Optional[List[ArgumentItem]] = None,
        advocates: Optional[List[str]] = None,
        connected_cases: Optional[List[str]] = None,
    ) -> str:
        """Build a semantically structured HTML document retaining issues, conclusions, precedents, and appearances."""
        wrapper = BeautifulSoup("<!DOCTYPE html><html><head></head><body></body></html>", "html.parser")
        head = wrapper.head
        body = wrapper.body

        # Head elements
        title_tag = wrapper.new_tag("title")
        title_tag.string = title
        head.append(title_tag)

        meta_charset = wrapper.new_tag("meta", attrs={"charset": "utf-8"})
        head.append(meta_charset)

        meta_viewport = wrapper.new_tag("meta", attrs={"name": "viewport", "content": "width=device-width, initial-scale=1.0"})
        head.append(meta_viewport)

        # Embedded modern stylesheet for clean presentation
        style = wrapper.new_tag("style")
        style.string = """
            body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif; line-height: 1.6; color: #1e293b; background: #f8fafc; margin: 0; padding: 24px; }
            .ik-clean-document { max-width: 960px; margin: 0 auto; background: #ffffff; border: 1px solid #e2e8f0; border-radius: 8px; box-shadow: 0 4px 6px -1px rgba(0,0,0,0.05); padding: 32px 40px; }
            .ik-doc-header h1 { font-size: 1.5rem; color: #0f172a; margin-top: 0; margin-bottom: 16px; border-bottom: 2px solid #e2e8f0; padding-bottom: 12px; }
            .ik-metadata { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; background: #f1f5f9; padding: 16px; border-radius: 6px; margin-bottom: 24px; font-size: 0.95rem; }
            .ik-metadata p { margin: 0; }
            .ik-section { margin-bottom: 24px; }
            .ik-section h3 { font-size: 1.15rem; color: #1e40af; border-bottom: 1px solid #cbd5e1; padding-bottom: 6px; margin-bottom: 12px; }
            .ik-badges { display: flex; flex-wrap: wrap; gap: 8px; list-style: none; padding: 0; margin: 0; }
            .ik-badge { background: #e0e7ff; color: #3730a3; padding: 4px 10px; border-radius: 9999px; font-size: 0.85rem; font-weight: 500; }
            .ik-list { list-style-type: square; padding-left: 20px; margin: 0; }
            .ik-list li { margin-bottom: 6px; }
            .ik-precedent-card { background: #f8fafc; border-left: 4px solid #3b82f6; padding: 10px 14px; margin-bottom: 8px; border-radius: 0 4px 4px 0; }
            .ik-treatment { font-size: 0.75rem; text-transform: uppercase; font-weight: bold; background: #dbeafe; color: #1d4ed8; padding: 2px 6px; border-radius: 4px; display: inline-block; margin-left: 6px; }
            .ik-judgment-body { font-size: 1.05rem; line-height: 1.8; color: #334155; margin-top: 24px; }
            .ik-judgment-body blockquote { margin: 16px 0; padding: 12px 20px; background: #f8fafc; border-left: 4px solid #94a3b8; font-style: italic; }
            .ik-judgment-body pre { background: #f1f5f9; padding: 16px; border-radius: 6px; overflow-x: auto; font-family: monospace; font-size: 0.9rem; }
            .ik-operative-order { background: #ecfdf5; border: 1px solid #a7f3d0; border-left: 6px solid #10b981; padding: 18px; border-radius: 6px; margin-top: 24px; }
            .ik-operative-order h3 { color: #065f46; margin-top: 0; margin-bottom: 8px; }
        """
        head.append(style)

        doc_container = wrapper.new_tag("div", attrs={"class": "ik-clean-document"})
        body.append(doc_container)

        # 1. Header
        header = wrapper.new_tag("header", attrs={"class": "ik-doc-header"})
        h1 = wrapper.new_tag("h1")
        h1.string = title
        header.append(h1)
        doc_container.append(header)

        # 2. Metadata Section
        meta_section = wrapper.new_tag("section", attrs={"class": "ik-metadata"})
        for label, val in (
            ("Court", court),
            ("Bench / Coram", bench),
            ("Judgment Date", judgment_date),
            ("Equivalent Citations", citations),
        ):
            if val:
                p = wrapper.new_tag("p")
                strong = wrapper.new_tag("strong")
                strong.string = f"{label}: "
                p.append(strong)
                p.append(str(val))
                meta_section.append(p)
        if meta_section.contents:
            doc_container.append(meta_section)

        # 3. Connected Cases Section
        if connected_cases:
            conn_sec = wrapper.new_tag("section", attrs={"class": "ik-section ik-connected-cases"})
            h3 = wrapper.new_tag("h3")
            h3.string = f"Connected Suits & Tagged Matters ({len(connected_cases)})"
            conn_sec.append(h3)
            ul = wrapper.new_tag("ul", attrs={"class": "ik-badges"})
            for c in connected_cases:
                li = wrapper.new_tag("li", attrs={"class": "ik-badge"})
                li.string = c
                ul.append(li)
            conn_sec.append(ul)
            doc_container.append(conn_sec)

        # 4. Appearances / Advocates Section
        if advocates:
            app_sec = wrapper.new_tag("section", attrs={"class": "ik-section ik-appearances"})
            h3 = wrapper.new_tag("h3")
            h3.string = "Appearances & Representation"
            app_sec.append(h3)
            ul = wrapper.new_tag("ul", attrs={"class": "ik-list"})
            for adv in advocates:
                li = wrapper.new_tag("li")
                li.string = adv
                ul.append(li)
            app_sec.append(ul)
            doc_container.append(app_sec)

        # 5. Issues Section
        if issues:
            iss_sec = wrapper.new_tag("section", attrs={"class": "ik-section ik-issues"})
            h3 = wrapper.new_tag("h3")
            h3.string = "Issues & Questions of Law"
            iss_sec.append(h3)
            ol = wrapper.new_tag("ol", attrs={"class": "ik-list"})
            for iss in issues:
                li = wrapper.new_tag("li")
                li.string = iss
                ol.append(li)
            iss_sec.append(ol)
            doc_container.append(iss_sec)

        # 6. Precedents Analyzed Section
        if precedents:
            prec_sec = wrapper.new_tag("section", attrs={"class": "ik-section ik-precedents"})
            h3 = wrapper.new_tag("h3")
            h3.string = "Precedents & Authorities Analyzed"
            prec_sec.append(h3)
            for p in precedents:
                card = wrapper.new_tag("div", attrs={"class": "ik-precedent-card"})
                strong = wrapper.new_tag("strong")
                strong.string = p.case_name or p.citation or "Cited Authority"
                card.append(strong)
                if p.treatment:
                    t_span = wrapper.new_tag("span", attrs={"class": "ik-treatment"})
                    t_span.string = p.treatment
                    card.append(t_span)
                if p.citation and p.case_name:
                    cite_p = wrapper.new_tag("div", style="font-size:0.9rem; color:#64748b;")
                    cite_p.string = p.citation
                    card.append(cite_p)
                if p.context:
                    ctx_p = wrapper.new_tag("p", style="font-size:0.9rem; margin-top:4px; margin-bottom:0;")
                    ctx_p.string = p.context
                    card.append(ctx_p)
                prec_sec.append(card)
            doc_container.append(prec_sec)

        # 7. Submissions & Arguments Section
        if arguments:
            arg_sec = wrapper.new_tag("section", attrs={"class": "ik-section ik-arguments"})
            h3 = wrapper.new_tag("h3")
            h3.string = "Submissions & Arguments"
            arg_sec.append(h3)
            for arg in arguments:
                p = wrapper.new_tag("p")
                strong = wrapper.new_tag("strong")
                strong.string = f"{arg.party_or_counsel}: "
                p.append(strong)
                p.append(arg.arguments)
                arg_sec.append(p)
            doc_container.append(arg_sec)

        # 8. Judgment / Order Main Body
        if judgments_div:
            main = wrapper.new_tag("main", attrs={"class": "ik-judgment-body"})
            for elem in judgments_div.find_all(["h1", "h2", "h3", "h4", "pre", "p", "blockquote"], recursive=True):
                # Skip duplicate banners
                if "premium-banner" in elem.get("class", []) or "docoptions" in elem.get("class", []):
                    continue
                text = elem.get_text(" ", strip=True)
                if not text:
                    continue
                tag = wrapper.new_tag(elem.name)
                tag.string = text
                main.append(tag)
            if main.contents:
                doc_container.append(main)

        # 9. Operative Order & Conclusion Section
        if operative_order or conclusion:
            op_sec = wrapper.new_tag("section", attrs={"class": "ik-operative-order"})
            h3 = wrapper.new_tag("h3")
            h3.string = "Operative Order / Conclusion"
            op_sec.append(h3)
            p = wrapper.new_tag("p", style="font-size: 1.1rem; font-weight: 500; margin: 0;")
            p.string = operative_order or conclusion
            op_sec.append(p)
            doc_container.append(op_sec)

        return str(wrapper)

    @staticmethod
    def _extract_cited_links(soup) -> tuple[List[str], List[str]]:
        """Extract linked case doc IDs from the document HTML for citation graphing."""
        cited_doc_ids: List[str] = []
        cited_urls: List[str] = []
        seen = set()
        for a in soup.find_all("a", href=True):
            href = a["href"].strip()
            match = re.search(r"/doc(?:fragment)?/(\d+)/", href)
            if not match:
                continue
            doc_id = match.group(1)
            if doc_id in seen:
                continue
            seen.add(doc_id)
            cited_doc_ids.append(doc_id)
            cited_urls.append(href)
        return cited_doc_ids, cited_urls

    def _download_pdf(self, page: Page, doc_id: str, target_path: Path) -> bool:
        """Download PDF using the on-page Get in PDF action or fallback PDF generation."""
        # Method 1: Click the Get in PDF button and capture Playwright download
        try:
            pdf_btn = page.query_selector("#pdfdoc, button:has-text('Get in PDF'), form[action*='pdf'] button")
            if pdf_btn and pdf_btn.is_visible():
                logger.info("Triggering PDF download button for doc %s...", doc_id)
                download = self.browser_mgr.download_file(
                    page,
                    trigger_action=lambda: pdf_btn.click(),
                    timeout_ms=30000,
                )
                if download:
                    download.save_as(str(target_path))
                    if self._is_valid_pdf(target_path):
                        logger.info("Saved and verified official PDF: %s (%d bytes)", target_path, target_path.stat().st_size)
                        return True
                    else:
                        logger.warning("Downloaded file for doc %s failed PDF header check. Removing corrupt file.", doc_id)
                        target_path.unlink(missing_ok=True)
        except Exception as e:
            logger.debug("PDF button download failed for doc %s: %s", doc_id, e)

        # Method 2: Direct PDF generation via page.pdf() if button download not available or failed
        try:
            logger.info("Generating high-quality PDF directly for doc %s...", doc_id)
            page.pdf(
                path=str(target_path),
                format="A4",
                margin={"top": "20mm", "bottom": "20mm", "left": "15mm", "right": "15mm"},
                print_background=True,
            )
            if self._is_valid_pdf(target_path):
                logger.info("Saved generated PDF to %s", target_path)
                return True
            else:
                logger.warning("Generated PDF for doc %s was empty or invalid.", doc_id)
                target_path.unlink(missing_ok=True)
                return False
        except Exception as e:
            logger.warning("Failed to generate PDF for doc %s: %s", doc_id, e)
            return False

    @staticmethod
    def _is_valid_pdf(file_path: Path) -> bool:
        """Verify that file exists and starts with valid %PDF- magic header."""
        try:
            if file_path.exists() and file_path.stat().st_size > 100:
                with open(file_path, "rb") as f:
                    header = f.read(5)
                    return header.startswith(b"%PDF-")
        except Exception:
            pass
        return False
