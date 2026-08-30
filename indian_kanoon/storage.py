"""SQLite database and filesystem storage management for Indian Kanoon crawler."""

import json
import logging
import re
import sqlite3
import shutil
from datetime import datetime
from pathlib import Path
from typing import Any, Dict, List, Optional

from .config import StorageConfig
from .doc_parser import DocumentData

logger = logging.getLogger(__name__)


class StorageManager:
    """Manages document file persistence, SQLite database, and crawler queue state."""

    def __init__(self, config: StorageConfig):
        self.config = config
        self.output_dir = Path(config.output_dir)
        self.output_dir.mkdir(parents=True, exist_ok=True)
        self.db_path = Path(config.db_path) if config.db_path else self.output_dir / "crawler.sqlite"
        self._init_db()

    def _get_connection(self) -> sqlite3.Connection:
        conn = sqlite3.connect(str(self.db_path), timeout=30.0)
        conn.row_factory = sqlite3.Row
        conn.execute("PRAGMA journal_mode = WAL;")
        conn.execute("PRAGMA synchronous = NORMAL;")
        conn.execute("PRAGMA busy_timeout = 10000;")
        return conn

    def _init_db(self):
        """Initialize SQLite database tables, indexes, and full-text search."""
        with self._get_connection() as conn:
            cursor = conn.cursor()

            # Crawl queue table for checkpointing and resuming
            cursor.execute("""
                CREATE TABLE IF NOT EXISTS crawl_queue (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    item_type TEXT NOT NULL,
                    key TEXT UNIQUE NOT NULL,
                    payload TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'pending',
                    retries INTEGER DEFAULT 0,
                    error_message TEXT,
                    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                    updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                );
            """)
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_queue_status ON crawl_queue(status);")
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_queue_type ON crawl_queue(item_type);")
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_queue_key ON crawl_queue(key);")

            cursor.execute("""
                CREATE TABLE IF NOT EXISTS crawl_manifests (
                    manifest_key TEXT PRIMARY KEY,
                    item_type TEXT NOT NULL,
                    payload TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'pending',
                    result_count INTEGER DEFAULT 0,
                    error_message TEXT,
                    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                    updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                );
            """)
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_manifest_status ON crawl_manifests(status);")
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_manifest_type ON crawl_manifests(item_type);")

            # Documents table for scraped judgment metadata
            cursor.execute("""
                CREATE TABLE IF NOT EXISTS documents (
                    doc_id TEXT PRIMARY KEY,
                    url TEXT NOT NULL,
                    title TEXT NOT NULL,
                    court TEXT,
                    case_type TEXT,
                    case_number TEXT,
                    parties TEXT,
                    bench TEXT,
                    citations TEXT,
                    judgment_date TEXT,
                    judgment_date_iso TEXT,
                    cites_count INTEGER DEFAULT 0,
                    cited_by_count INTEGER DEFAULT 0,
                    acts TEXT,
                    sections TEXT,
                    outcome TEXT,
                    pdf_path TEXT,
                    text_path TEXT,
                    markdown_path TEXT,
                    json_path TEXT,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );
            """)
            self._ensure_document_columns(cursor)
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_docs_court ON documents(court);")
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_docs_date ON documents(judgment_date);")

            cursor.execute("""
                CREATE TABLE IF NOT EXISTS document_citations (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_doc_id TEXT NOT NULL,
                    target_doc_id TEXT NOT NULL,
                    target_url TEXT,
                    relation_type TEXT DEFAULT 'linked',
                    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE(source_doc_id, target_doc_id, relation_type)
                );
            """)
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_citations_source ON document_citations(source_doc_id);")
            cursor.execute("CREATE INDEX IF NOT EXISTS idx_citations_target ON document_citations(target_doc_id);")

            # Full text search (FTS5) table for offline semantic and keyword search
            cursor.execute("""
                CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts USING fts5(
                    doc_id UNINDEXED,
                    title,
                    court,
                    content,
                    tokenize = 'porter unicode61'
                );
            """)

            conn.commit()

    def _ensure_document_columns(self, cursor):
        """Add any newly introduced document columns to existing databases."""
        cursor.execute("PRAGMA table_info(documents)")
        existing = {row["name"] for row in cursor.fetchall()}
        columns = {
            "case_type": "TEXT",
            "case_number": "TEXT",
            "parties": "TEXT",
            "judgment_date_iso": "TEXT",
            "acts": "TEXT",
            "sections": "TEXT",
            "outcome": "TEXT",
            "conclusion": "TEXT",
            "operative_order": "TEXT",
            "issues": "TEXT",
            "precedents": "TEXT",
            "arguments": "TEXT",
            "advocates": "TEXT",
            "connected_cases": "TEXT",
        }
        for name, col_type in columns.items():
            if name not in existing:
                cursor.execute(f"ALTER TABLE documents ADD COLUMN {name} {col_type};")

    # Queue management methods
    def enqueue_item(self, item_type: str, key: str, payload: Dict[str, Any]) -> bool:
        """Enqueue an item if it doesn't already exist."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            try:
                cursor.execute(
                    """
                    INSERT INTO crawl_queue (item_type, key, payload, status)
                    VALUES (?, ?, ?, 'pending')
                    ON CONFLICT(key) DO NOTHING;
                    """,
                    (item_type, key, json.dumps(payload)),
                )
                conn.commit()
                return cursor.rowcount > 0
            except Exception as e:
                logger.error("Error enqueuing item %s: %s", key, e)
                return False

    def is_document_crawled(self, doc_id: str) -> bool:
        """Check if document is already saved in the database."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute("SELECT 1 FROM documents WHERE doc_id = ?", (doc_id,))
            return cursor.fetchone() is not None

    def mark_queue_item(self, key: str, status: str, error_message: Optional[str] = None):
        """Update the status of a queue item."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute(
                """
                UPDATE crawl_queue
                SET status = ?, error_message = ?, updated_at = CURRENT_TIMESTAMP
                WHERE key = ?;
                """,
                (status, error_message, key),
            )
            conn.commit()

    def get_pending_items(self, item_type: Optional[str] = None, limit: int = 100) -> List[Dict[str, Any]]:
        """Get pending items from the queue."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            if item_type:
                cursor.execute(
                    "SELECT * FROM crawl_queue WHERE status = 'pending' AND item_type = ? ORDER BY id ASC LIMIT ?",
                    (item_type, limit),
                )
            else:
                cursor.execute(
                    "SELECT * FROM crawl_queue WHERE status = 'pending' ORDER BY id ASC LIMIT ?",
                    (limit,),
                )
            rows = cursor.fetchall()
            return [dict(row) for row in rows]

    def enqueue_manifest(self, manifest_key: str, item_type: str, payload: Dict[str, Any]) -> bool:
        """Create a resumable manifest entry for a crawl job."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            try:
                cursor.execute(
                    """
                    INSERT INTO crawl_manifests (manifest_key, item_type, payload, status)
                    VALUES (?, ?, ?, 'pending')
                    ON CONFLICT(manifest_key) DO NOTHING;
                    """,
                    (manifest_key, item_type, json.dumps(payload)),
                )
                conn.commit()
                return cursor.rowcount > 0
            except Exception as e:
                logger.error("Error enqueuing manifest %s: %s", manifest_key, e)
                return False

    def get_pending_manifests(self) -> List[Dict[str, Any]]:
        """Return all pending crawl manifests."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute(
                "SELECT * FROM crawl_manifests WHERE status IN ('pending', 'failed') ORDER BY created_at ASC"
            )
            return [dict(row) for row in cursor.fetchall()]

    def mark_manifest(self, manifest_key: str, status: str, result_count: int = 0, error_message: Optional[str] = None):
        """Update crawl manifest state."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute(
                """
                UPDATE crawl_manifests
                SET status = ?, result_count = ?, error_message = ?, updated_at = CURRENT_TIMESTAMP
                WHERE manifest_key = ?;
                """,
                (status, result_count, error_message, manifest_key),
            )
            conn.commit()

    def update_manifest_payload(self, manifest_key: str, payload: Dict[str, Any]):
        """Update the stored payload for a crawl manifest."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute(
                """
                UPDATE crawl_manifests
                SET payload = ?, updated_at = CURRENT_TIMESTAMP
                WHERE manifest_key = ?;
                """,
                (json.dumps(payload), manifest_key),
            )
            conn.commit()

    def get_doc_dir(
        self,
        doc_id: str,
        court_folder: Optional[str] = None,
        year_folder: Optional[str] = None,
        judgment_date: Optional[str] = None,
    ) -> Path:
        """Get or create the storage directory for a specific document with path traversal protection."""
        clean_doc_id = self._sanitize_filename(str(doc_id))
        court_clean = self._sanitize_filename(court_folder or "general")
        if self.config.organize_by_judgment_month:
            date_parts = self._extract_date_parts(judgment_date)
            if date_parts:
                year_clean, month_clean, _day_clean = date_parts
                doc_dir = (self.output_dir / court_clean / year_clean / month_clean).resolve()
            else:
                year_clean = self._sanitize_filename(str(year_folder or "all"))
                doc_dir = (self.output_dir / court_clean / year_clean).resolve()
        elif self.config.organize_by_judgment_date:
            date_parts = self._extract_date_parts(judgment_date)
            if date_parts:
                year_clean, month_clean, day_clean = date_parts
                doc_dir = (self.output_dir / court_clean / year_clean / month_clean / day_clean).resolve()
            else:
                year_clean = self._sanitize_filename(str(year_folder or "all"))
                doc_dir = (self.output_dir / court_clean / year_clean).resolve()
        else:
            year_clean = self._sanitize_filename(str(year_folder or "all"))
            doc_dir = (self.output_dir / court_clean / year_clean).resolve()
        base_dir = self.output_dir.resolve()

        # Security check: Ensure target path is strictly inside base output_dir
        if not str(doc_dir).startswith(str(base_dir)):
            raise ValueError(f"Path traversal detected: {doc_dir} is outside {base_dir}")

        doc_dir.mkdir(parents=True, exist_ok=True)
        return doc_dir

    # Document saving methods
    def save_document(
        self,
        doc_data: DocumentData,
        court_folder: Optional[str] = None,
        year_folder: Optional[str] = None,
    ) -> Dict[str, Optional[str]]:
        """Save document metadata and files to disk and index in SQLite + FTS5."""
        doc_dir = self.get_doc_dir(
            doc_id=doc_data.doc_id,
            court_folder=court_folder or doc_data.court,
            year_folder=year_folder,
            judgment_date=doc_data.judgment_date,
        )

        pdf_path_str = None
        text_path_str = None
        markdown_path_str = None
        json_path_str = None

        # 1. Plain text file
        if self.config.save_text and doc_data.clean_text:
            text_file = doc_dir / f"{doc_data.doc_id}.txt"
            text_file.write_text(doc_data.clean_text, encoding="utf-8")
            text_path_str = str(text_file)

        # 2. Markdown file
        if self.config.save_markdown and doc_data.markdown_text:
            md_file = doc_dir / f"{doc_data.doc_id}.md"
            md_file.write_text(doc_data.markdown_text, encoding="utf-8")
            markdown_path_str = str(md_file)

        # 3. Raw HTML
        if self.config.save_raw_html and doc_data.raw_html:
            html_file = doc_dir / f"{doc_data.doc_id}.html"
            html_file.write_text(doc_data.raw_html, encoding="utf-8")

        # 4. JSON metadata
        if self.config.save_json:
            json_file = doc_dir / f"{doc_data.doc_id}.json"
            meta_dict = doc_data.model_dump(exclude={"raw_html"})
            json_file.write_text(json.dumps(meta_dict, indent=2, ensure_ascii=False), encoding="utf-8")
            json_path_str = str(json_file)

        # 5. PDF path
        if doc_data.pdf_downloaded and doc_data.pdf_filename:
            pdf_file = doc_dir / doc_data.pdf_filename
            pdf_path_str = str(pdf_file)

        # Record in database and update FTS5 search index
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute(
                """
                INSERT INTO documents (
                    doc_id, url, title, court, case_type, case_number, parties, bench, citations,
                    judgment_date, judgment_date_iso, cites_count, cited_by_count, acts, sections, outcome,
                    conclusion, operative_order, issues, precedents, arguments, advocates, connected_cases,
                    pdf_path, text_path, markdown_path, json_path
                )
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                ON CONFLICT(doc_id) DO UPDATE SET
                    title = excluded.title,
                    court = excluded.court,
                    case_type = excluded.case_type,
                    case_number = excluded.case_number,
                    parties = excluded.parties,
                    bench = excluded.bench,
                    citations = excluded.citations,
                    judgment_date = excluded.judgment_date,
                    judgment_date_iso = excluded.judgment_date_iso,
                    cites_count = excluded.cites_count,
                    cited_by_count = excluded.cited_by_count,
                    acts = excluded.acts,
                    sections = excluded.sections,
                    outcome = excluded.outcome,
                    conclusion = excluded.conclusion,
                    operative_order = excluded.operative_order,
                    issues = excluded.issues,
                    precedents = excluded.precedents,
                    arguments = excluded.arguments,
                    advocates = excluded.advocates,
                    connected_cases = excluded.connected_cases,
                    pdf_path = COALESCE(excluded.pdf_path, documents.pdf_path),
                    text_path = COALESCE(excluded.text_path, documents.text_path),
                    markdown_path = COALESCE(excluded.markdown_path, documents.markdown_path),
                    json_path = COALESCE(excluded.json_path, documents.json_path);
                """,
                (
                    doc_data.doc_id,
                    doc_data.url,
                    doc_data.title,
                    doc_data.court,
                    doc_data.case_type,
                    doc_data.case_number,
                    doc_data.parties,
                    doc_data.bench,
                    doc_data.citations,
                    doc_data.judgment_date,
                    doc_data.judgment_date_iso,
                    doc_data.cites_count,
                    doc_data.cited_by_count,
                    json.dumps(doc_data.acts, ensure_ascii=False),
                    json.dumps(doc_data.sections, ensure_ascii=False),
                    doc_data.outcome,
                    doc_data.conclusion,
                    doc_data.operative_order,
                    json.dumps(doc_data.issues, ensure_ascii=False),
                    json.dumps([p.model_dump() for p in doc_data.precedents_analyzed], ensure_ascii=False),
                    json.dumps([a.model_dump() for a in doc_data.arguments], ensure_ascii=False),
                    json.dumps(doc_data.advocates, ensure_ascii=False),
                    json.dumps(doc_data.connected_cases, ensure_ascii=False),
                    pdf_path_str,
                    text_path_str,
                    markdown_path_str,
                    json_path_str,
                ),
            )

            # Update FTS5 search index
            cursor.execute("DELETE FROM documents_fts WHERE doc_id = ?", (doc_data.doc_id,))
            cursor.execute(
                """
                INSERT INTO documents_fts (doc_id, title, court, content)
                VALUES (?, ?, ?, ?);
                """,
                (doc_data.doc_id, doc_data.title, doc_data.court or "", doc_data.clean_text or ""),
            )

            cursor.execute("DELETE FROM document_citations WHERE source_doc_id = ?", (doc_data.doc_id,))
            for target_doc_id, target_url in zip(doc_data.cited_doc_ids, doc_data.cited_urls):
                cursor.execute(
                    """
                    INSERT OR IGNORE INTO document_citations (source_doc_id, target_doc_id, target_url, relation_type)
                    VALUES (?, ?, ?, 'linked');
                    """,
                    (doc_data.doc_id, target_doc_id, target_url),
                )
            conn.commit()

        return {
            "pdf": pdf_path_str,
            "text": text_path_str,
            "markdown": markdown_path_str,
            "json": json_path_str,
        }

    def get_document_data(self, doc_id: str) -> Optional[DocumentData]:
        """Load a stored document from disk or SQLite into a full DocumentData object."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute("SELECT * FROM documents WHERE doc_id = ?", (doc_id,))
            row = cursor.fetchone()
            if not row:
                return None

            row_dict = dict(row)

            # Try to read JSON metadata file first if available
            json_path = row_dict.get("json_path")
            if json_path and Path(json_path).exists():
                try:
                    data = json.loads(Path(json_path).read_text(encoding="utf-8"))
                    return DocumentData(**data)
                except Exception as e:
                    logger.debug("Failed reading JSON metadata for doc %s: %s", doc_id, e)

            # Fallback: construct from SQLite row
            text_path = row_dict.get("text_path")
            clean_text = ""
            if text_path and Path(text_path).exists():
                try:
                    clean_text = Path(text_path).read_text(encoding="utf-8")
                except Exception:
                    pass

            if not clean_text:
                try:
                    cursor.execute("SELECT content FROM documents_fts WHERE doc_id = ?", (doc_id,))
                    fts_row = cursor.fetchone()
                    if fts_row and fts_row["content"]:
                        clean_text = fts_row["content"]
                except Exception:
                    pass

            if not clean_text:
                clean_text = f"{row_dict.get('title', '')}\n{row_dict.get('operative_order', '')}\n{row_dict.get('acts', '')}"

            markdown_path = row_dict.get("markdown_path")
            markdown_text = ""
            if markdown_path and Path(markdown_path).exists():
                try:
                    markdown_text = Path(markdown_path).read_text(encoding="utf-8")
                except Exception:
                    pass

            acts = []
            if row_dict.get("acts"):
                try:
                    acts = json.loads(row_dict["acts"])
                except Exception:
                    pass

            sections = []
            if row_dict.get("sections"):
                try:
                    sections = json.loads(row_dict["sections"])
                except Exception:
                    pass

            issues = []
            if row_dict.get("issues"):
                try:
                    issues = json.loads(row_dict["issues"])
                except Exception:
                    pass

            advocates = []
            if row_dict.get("advocates"):
                try:
                    advocates = json.loads(row_dict["advocates"])
                except Exception:
                    pass

            connected_cases = []
            if row_dict.get("connected_cases"):
                try:
                    connected_cases = json.loads(row_dict["connected_cases"])
                except Exception:
                    pass

            precedents_list = []
            if row_dict.get("precedents"):
                try:
                    raw_p = json.loads(row_dict["precedents"])
                    precedents_list = [p if isinstance(p, dict) else {"citation": str(p)} for p in raw_p]
                except Exception:
                    pass

            args_list = []
            if row_dict.get("arguments"):
                try:
                    raw_a = json.loads(row_dict["arguments"])
                    args_list = [a if isinstance(a, dict) else {"party_or_counsel": "Counsel", "arguments": str(a)} for a in raw_a]
                except Exception:
                    pass

            return DocumentData(
                doc_id=row_dict["doc_id"],
                url=row_dict.get("url", f"https://indiankanoon.org/doc/{doc_id}/"),
                title=row_dict.get("title", f"Document {doc_id}"),
                court=row_dict.get("court"),
                case_type=row_dict.get("case_type"),
                case_number=row_dict.get("case_number"),
                parties=row_dict.get("parties"),
                bench=row_dict.get("bench"),
                citations=row_dict.get("citations"),
                judgment_date=row_dict.get("judgment_date"),
                judgment_date_iso=row_dict.get("judgment_date_iso"),
                cites_count=row_dict.get("cites_count", 0),
                cited_by_count=row_dict.get("cited_by_count", 0),
                acts=acts,
                sections=sections,
                outcome=row_dict.get("outcome"),
                conclusion=row_dict.get("conclusion"),
                operative_order=row_dict.get("operative_order"),
                issues=issues,
                precedents_analyzed=precedents_list,
                arguments=args_list,
                advocates=advocates,
                connected_cases=connected_cases,
                clean_text=clean_text,
                markdown_text=markdown_text,
                pdf_downloaded=bool(row_dict.get("pdf_path")),
                pdf_filename=Path(row_dict["pdf_path"]).name if row_dict.get("pdf_path") else None,
            )

    def get_all_documents(self, limit: Optional[int] = None) -> List[DocumentData]:
        """Retrieve all stored documents as DocumentData objects."""
        docs: List[DocumentData] = []
        with self._get_connection() as conn:
            cursor = conn.cursor()
            query = "SELECT doc_id FROM documents ORDER BY created_at DESC"
            if limit:
                query += f" LIMIT {int(limit)}"
            cursor.execute(query)
            doc_ids = [row["doc_id"] for row in cursor.fetchall()]

        for d_id in doc_ids:
            doc = self.get_document_data(d_id)
            if doc:
                docs.append(doc)
        return docs

    def lookup_by_citation(self, citation: str, limit: int = 10) -> List[Dict[str, Any]]:
        """Look up judgments matching a legal citation string (SCC, AIR, SCR, etc.)."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            query = f"%{citation.strip()}%"
            cursor.execute(
                """
                SELECT doc_id, title, court, judgment_date, citations, outcome
                FROM documents
                WHERE citations LIKE ?
                   OR precedents LIKE ?
                   OR title LIKE ?
                LIMIT ?;
                """,
                (query, query, query, limit),
            )
            return [dict(row) for row in cursor.fetchall()]

    def get_citation_graph(self, doc_id: str) -> Dict[str, Any]:
        """Compute the outgoing and incoming citation graph network for a document."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            # Outgoing: Cases cited by this document
            cursor.execute(
                """
                SELECT c.target_doc_id as doc_id, COALESCE(d.title, 'Document #' || c.target_doc_id) as title,
                       d.court, d.judgment_date, 'outgoing' as direction
                FROM document_citations c
                LEFT JOIN documents d ON c.target_doc_id = d.doc_id
                WHERE c.source_doc_id = ?;
                """,
                (doc_id,),
            )
            outgoing = [dict(row) for row in cursor.fetchall()]

            # Incoming: Cases that cite this document
            cursor.execute(
                """
                SELECT c.source_doc_id as doc_id, COALESCE(d.title, 'Document #' || c.source_doc_id) as title,
                       d.court, d.judgment_date, 'incoming' as direction
                FROM document_citations c
                LEFT JOIN documents d ON c.source_doc_id = d.doc_id
                WHERE c.target_doc_id = ?;
                """,
                (doc_id,),
            )
            incoming = [dict(row) for row in cursor.fetchall()]

            # Target doc info
            cursor.execute("SELECT doc_id, title, court, judgment_date FROM documents WHERE doc_id = ?", (doc_id,))
            root = cursor.fetchone()
            root_dict = dict(root) if root else {"doc_id": doc_id, "title": f"Document {doc_id}"}

            return {
                "root": root_dict,
                "cites": outgoing,
                "cited_by": incoming,
                "total_cites": len(outgoing),
                "total_cited_by": len(incoming),
            }

    def export_embeddings_corpus(self, output_path: Path, max_chunk_chars: int = 1200) -> int:
        """Export chunked, embedding-ready JSONL corpus for vector DB indexing."""
        from .ai_research import LegalResearchEngine
        engine = LegalResearchEngine()
        docs = self.get_all_documents()
        total_chunks = 0

        output_path = Path(output_path)
        output_path.parent.mkdir(parents=True, exist_ok=True)

        with open(output_path, "w", encoding="utf-8") as f:
            for doc in docs:
                chunks = engine.chunk_document_for_embeddings(doc, max_chunk_chars=max_chunk_chars)
                for chunk in chunks:
                    f.write(json.dumps(chunk.model_dump(), ensure_ascii=False) + "\n")
                    total_chunks += 1

        return total_chunks

    def get_related_cases(self, doc_id: str, limit: int = 20) -> List[Dict[str, Any]]:
        """Return cases related through citation links."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute(
                """
                SELECT d.doc_id, d.title, d.court, d.judgment_date, c.target_url
                FROM document_citations c
                JOIN documents d ON d.doc_id = c.target_doc_id
                WHERE c.source_doc_id = ?
                ORDER BY d.judgment_date DESC
                LIMIT ?;
                """,
                (doc_id, limit),
            )
            return [dict(row) for row in cursor.fetchall()]

    @staticmethod
    def _extract_date_parts(judgment_date: Optional[str]) -> Optional[tuple[str, str, str]]:
        """Convert a judgment date string into YYYY/MM/DD folder components."""
        if not judgment_date:
            return None
        cleaned = judgment_date.replace(",", "").strip()
        for fmt in ("%d %B %Y", "%d %b %Y", "%Y-%m-%d"):
            try:
                dt = datetime.strptime(cleaned, fmt)
                return (f"{dt.year:04d}", f"{dt.month:02d}", f"{dt.day:02d}")
            except ValueError:
                continue
        return None

    def search_local_docs(
        self,
        query: str,
        limit: int = 20,
        court: Optional[str] = None,
        year: Optional[int] = None,
        date_from: Optional[str] = None,
        date_to: Optional[str] = None,
    ) -> List[Dict[str, Any]]:
        """Search already-crawled documents locally using SQLite Full-Text Search (FTS5)."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            try:
                where_clauses = ["documents_fts MATCH ?"]
                params: List[Any] = [query]

                if court:
                    where_clauses.append("LOWER(COALESCE(d.court, '')) LIKE ?")
                    params.append(f"%{court.lower()}%")

                if year:
                    where_clauses.append("d.judgment_date LIKE ?")
                    params.append(f"%{year}%")

                if date_from:
                    where_clauses.append("date(replace(d.judgment_date, ',', '')) >= date(?)")
                    params.append(date_from)

                if date_to:
                    where_clauses.append("date(replace(d.judgment_date, ',', '')) <= date(?)")
                    params.append(date_to)

                where_sql = " AND ".join(where_clauses)
                params.append(limit)

                cursor.execute(
                    f"""
                    SELECT d.doc_id, d.title, d.court, d.judgment_date, d.pdf_path,
                           snippet(documents_fts, 3, '[bold yellow]', '[/bold yellow]', '...', 25) as matched_snippet
                    FROM documents_fts f
                    JOIN documents d ON f.doc_id = d.doc_id
                    WHERE {where_sql}
                    ORDER BY bm25(documents_fts)
                    LIMIT ?;
                    """,
                    params,
                )
                rows = cursor.fetchall()
                return [dict(row) for row in rows]
            except Exception as e:
                logger.warning("FTS query error for '%s': %s", query, e)
                return []

    def get_stats(self) -> Dict[str, Any]:
        """Get statistics about the crawled data and queue state."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute("SELECT count(*) FROM documents")
            total_docs = cursor.fetchone()[0]

            cursor.execute("SELECT count(*) FROM documents WHERE pdf_path IS NOT NULL")
            total_pdfs = cursor.fetchone()[0]

            cursor.execute("SELECT status, count(*) FROM crawl_queue GROUP BY status")
            queue_stats = dict(cursor.fetchall())

            cursor.execute("SELECT status, count(*) FROM crawl_manifests GROUP BY status")
            manifest_stats = dict(cursor.fetchall())

            cursor.execute("SELECT court, count(*) FROM documents GROUP BY court ORDER BY count(*) DESC LIMIT 10")
            top_courts = dict(cursor.fetchall())

            return {
                "total_documents": total_docs,
                "total_pdfs": total_pdfs,
                "queue": queue_stats,
                "manifests": manifest_stats,
                "top_courts": top_courts,
            }

    def export_jsonl(self, output_path: Path) -> int:
        """Export all crawled documents from the database to a JSONL file."""
        count = 0
        with self._get_connection() as conn, open(output_path, "w", encoding="utf-8") as f:
            cursor = conn.cursor()
            cursor.execute("SELECT * FROM documents ORDER BY created_at ASC")
            for row in cursor:
                f.write(json.dumps(dict(row), ensure_ascii=False) + "\n")
                count += 1
        return count

    def export_csv(self, output_path: Path) -> int:
        """Export all crawled documents from the database to a CSV file."""
        import csv

        count = 0
        with self._get_connection() as conn, open(output_path, "w", encoding="utf-8", newline="") as f:
            cursor = conn.cursor()
            cursor.execute("SELECT * FROM documents ORDER BY created_at ASC")
            rows = cursor.fetchall()
            if not rows:
                return 0
            writer = csv.DictWriter(f, fieldnames=rows[0].keys())
            writer.writeheader()
            for row in rows:
                writer.writerow(dict(row))
                count += 1
        return count

    def audit_integrity(self) -> Dict[str, Any]:
        """Run a lightweight integrity audit over stored artifacts."""
        with self._get_connection() as conn:
            cursor = conn.cursor()
            cursor.execute("SELECT doc_id, pdf_path, text_path, markdown_path, json_path FROM documents")
            docs = cursor.fetchall()

        missing_files = 0
        missing_pdf = 0
        for row in docs:
            for field in ("pdf_path", "text_path", "markdown_path", "json_path"):
                path = row[field]
                if not path:
                    continue
                if not Path(path).exists():
                    missing_files += 1
                    if field == "pdf_path":
                        missing_pdf += 1

        return {
            "documents": len(docs),
            "missing_files": missing_files,
            "missing_pdfs": missing_pdf,
        }

    def reset_storage(self) -> Dict[str, Any]:
        """Delete the current crawl corpus and SQLite database for a clean dev reset."""
        removed = {
            "output_dir": str(self.output_dir),
            "db_path": str(self.db_path),
            "removed_output": False,
            "removed_db": False,
        }

        if self.db_path.exists():
            try:
                self.db_path.unlink()
                for suffix in ("-wal", "-shm"):
                    aux = Path(f"{self.db_path}{suffix}")
                    if aux.exists():
                        aux.unlink()
                removed["removed_db"] = True
            except Exception as e:
                logger.warning("Failed to remove database %s: %s", self.db_path, e)

        if self.output_dir.exists():
            try:
                for child in self.output_dir.iterdir():
                    if child.name == ".gitignore":
                        continue
                    if child.is_dir():
                        shutil.rmtree(child, ignore_errors=True)
                    else:
                        child.unlink(missing_ok=True)
                removed["removed_output"] = True
            except Exception as e:
                logger.warning("Failed to reset output directory %s: %s", self.output_dir, e)

        self.output_dir.mkdir(parents=True, exist_ok=True)
        self._init_db()
        return removed

    @staticmethod
    def _sanitize_filename(name: str) -> str:
        """Sanitize strings for directory/file names, neutralizing path traversal."""
        if not name:
            return "unknown"
        # Strip path traversal components like ../ or / or \
        clean = re.sub(r"[\\/]+", "_", name)
        clean = re.sub(r"[^\w\s-]", "", clean).strip().lower()
        clean = re.sub(r"[-\s]+", "_", clean)
        return clean or "unknown"
