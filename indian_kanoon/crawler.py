"""Master Crawler orchestrating hierarchy discovery, search pagination, and document scraping."""

import logging
import json
from datetime import datetime
from typing import Callable, List, Optional
from rich.progress import Progress, SpinnerColumn, BarColumn, TextColumn, TimeElapsedColumn

from .config import CrawlerConfig
from .browser import BrowserManager
from .hierarchy import HierarchyExplorer, MonthInfo, YearInfo
from .search import SearchScraper, SearchResultItem
from .doc_parser import DocumentParser, DocumentData
from .storage import StorageManager

logger = logging.getLogger(__name__)


class IndianKanoonCrawler:
    """Enterprise crawler for Indian Kanoon with CloakBrowser anti-bot evasion."""

    def __init__(self, config: CrawlerConfig):
        self.config = config
        self.browser_mgr = BrowserManager(config.browser)
        self.storage = StorageManager(config.storage)
        self.hierarchy = HierarchyExplorer(self.browser_mgr, config.base_url)
        self.search = SearchScraper(self.browser_mgr, config.base_url)
        self.doc_parser = DocumentParser(self.browser_mgr, config.base_url)
        self._stopped = False

    def start(self):
        """Initialize browser engine."""
        self.browser_mgr.start()

    def close(self):
        """Shutdown browser engine and release resources."""
        self.browser_mgr.close()

    def __enter__(self):
        self.start()
        return self

    def __exit__(self, exc_type, exc_val, exc_tb):
        self.close()

    def stop(self):
        """Flag the crawler to stop gracefully."""
        self._stopped = True

    def crawl_browse(
        self,
        progress_callback: Optional[Callable[[str, int, int], None]] = None,
    ) -> int:
        """Crawl Indian Kanoon based on court, year, and month filters from /browse/."""
        logger.info("Starting browse hierarchy crawl...")
        total_scraped = 0
        if self.config.resume:
            pending_before = len(self.storage.get_pending_manifests())
            logger.info("Resume enabled: %d crawl manifest(s) pending or failed before crawl start", pending_before)

        # Step 1: Discover / Filter courts
        all_courts = self.hierarchy.get_all_courts()
        if not all_courts and self.browser_mgr.proxy_blocked:
            logger.warning("Browse root blocked while using proxy; retrying once without proxy.")
            self.browser_mgr.restart_without_proxy()
            all_courts = self.hierarchy.get_all_courts()
        if not all_courts:
            logger.error("No courts discovered from /browse/")
            return 0

        target_courts = all_courts
        if self.config.courts:
            court_filter_set = set(c.lower() for c in self.config.courts)
            target_courts = [c for c in all_courts if c.court_id.lower() in court_filter_set]

        logger.info("Selected %d court(s) to process", len(target_courts))

        jobs = []
        for court in target_courts:
            if self._stopped:
                break

            logger.info("Exploring court: %s (%s)", court.name, court.court_id)
            years = self.hierarchy.get_court_years(court.court_id)

            # Filter years if specified
            if self.config.start_year:
                years = [y for y in years if y.year >= self.config.start_year]
            if self.config.end_year:
                years = [y for y in years if y.year <= self.config.end_year]

            logger.info("Court %s has %d matching year(s)", court.court_id, len(years))

            for y_info in years:
                if self._stopped:
                    break

                # If specific months are requested or if we can crawl month-by-month
                months = self.hierarchy.get_year_months(court.court_id, y_info.year)
                if self.config.months:
                    # Filter by month name / index (1 -> January, etc.)
                    month_names = [
                        "january", "february", "march", "april", "may", "june",
                        "july", "august", "september", "october", "november", "december"
                    ]
                    target_names = {month_names[m - 1] for m in self.config.months if 1 <= m <= 12}
                    months = [m for m in months if m.month_name.lower() in target_names]

                if months:
                    for m_info in months:
                        if self._stopped:
                            break
                        query = m_info.search_query or f"doctypes:{court.court_id} year:{y_info.year}"
                        manifest_key = self._build_manifest_key(court.court_id, y_info.year, query)
                        jobs.append((manifest_key, query, court.court_id, str(y_info.year)))
                else:
                    # Fallback to direct year query
                    query = f"doctypes:{court.court_id} year:{y_info.year}"
                    manifest_key = self._build_manifest_key(court.court_id, y_info.year, query)
                    jobs.append((manifest_key, query, court.court_id, str(y_info.year)))

        for manifest_key, query, court_folder, year_folder in jobs:
            self.storage.enqueue_manifest(
                manifest_key,
                "browse_query",
                {"query": query, "court_folder": court_folder, "year_folder": year_folder, "last_page": 0},
            )

        pending_jobs = self._load_pending_browse_jobs()
        logger.info("Prepared %d browse job(s); %d pending/failed job(s) will run", len(jobs), len(pending_jobs))

        if self.config.workers > 1 and len(pending_jobs) > 1:
            logger.warning(
                "Concurrent workers are disabled for the sync Playwright browser stack; running browse jobs sequentially."
            )

        for manifest_key, query, court_folder, year_folder, start_page in pending_jobs:
            if self._stopped:
                break
            scraped = self._crawl_query_job(
                manifest_key,
                query=query,
                court_folder=court_folder,
                year_folder=year_folder,
                start_page=start_page,
            )
            total_scraped += scraped
            if self.config.max_docs and total_scraped >= self.config.max_docs:
                logger.info("Reached maximum doc limit (%d)", self.config.max_docs)
                return total_scraped

        return total_scraped

    def _build_manifest_key(self, court_id: str, year: int, query: str) -> str:
        """Create a stable manifest key for a browse query."""
        safe_query = query.replace(" ", "_")
        return f"browse:{court_id}:{year}:{safe_query}"

    def _load_pending_browse_jobs(self):
        """Load crawl jobs that still need to be processed."""
        manifests = self.storage.get_pending_manifests()
        pending = []
        for row in manifests:
            if row.get("item_type") != "browse_query":
                continue
            try:
                payload = json.loads(row["payload"])
            except Exception:
                continue
            pending.append(
                (
                    row["manifest_key"],
                    payload["query"],
                    payload.get("court_folder"),
                    payload.get("year_folder"),
                    int(payload.get("last_page", 0)),
                )
            )
        return pending

    def crawl_search_query(
        self,
        query: str,
        court_folder: Optional[str] = None,
        year_folder: Optional[str] = None,
        manifest_key: Optional[str] = None,
        start_page: int = 0,
        ) -> int:
        """Execute a search query and download all matching documents across pages."""
        logger.info("Crawling search query: '%s'", query)
        count = 0
        seen_doc_ids = set()

        with self.browser_mgr.page() as page:
            def on_page_state(page_num: int, ended: bool = False):
                if manifest_key and ended is not None:
                    next_page = page_num + 1 if ended else page_num + 1
                    self.storage.update_manifest_payload(
                        manifest_key,
                        {
                            "query": query,
                            "court_folder": court_folder,
                            "year_folder": year_folder,
                            "last_page": next_page,
                        },
                    )

            for item in self.search.iterate_search_results(
                query=query,
                max_pages=self.config.max_pages_per_query,
                start_page=start_page,
                delay_min=self.config.delay_min,
                delay_max=self.config.delay_max,
                page_state_callback=on_page_state,
            ):
                if self._stopped:
                    break

                if item.doc_id in seen_doc_ids:
                    logger.info("Duplicate doc %s on query page stream, skipping.", item.doc_id)
                    continue
                seen_doc_ids.add(item.doc_id)

                # Deduplication check
                if self.config.resume and self.storage.is_document_crawled(item.doc_id):
                    logger.info("Doc %s already crawled, skipping.", item.doc_id)
                    continue

                # Scrape document
                doc_data = self.scrape_document(
                    doc_id=item.doc_id,
                    court_folder=court_folder or item.court,
                    year_folder=year_folder,
                    page=page,
                )

                if doc_data:
                    count += 1
                    logger.info(
                        "[%d] Successfully scraped: %s (%s)",
                        count,
                        doc_data.title[:60],
                        doc_data.doc_id,
                    )

                if self.config.max_docs and count >= self.config.max_docs:
                    logger.info("Reached maximum doc limit (%d) for query '%s'", self.config.max_docs, query)
                    break

                self.browser_mgr.sleep_random(self.config.delay_min, self.config.delay_max)

        return count

    def _crawl_query_job(
        self,
        manifest_key: str,
        query: str,
        court_folder: Optional[str],
        year_folder: Optional[str],
        start_page: int = 0,
    ) -> int:
        """Run one crawl query job and persist its manifest state."""
        try:
            result = self.crawl_search_query(
                query=query,
                court_folder=court_folder,
                year_folder=year_folder,
                manifest_key=manifest_key,
                start_page=start_page,
            )
            self.storage.mark_manifest(manifest_key, "completed", result_count=result)
            return result
        except Exception as e:
            logger.error("Browse job failed for %s: %s", manifest_key, e)
            self.storage.mark_manifest(manifest_key, "failed", error_message=str(e))
            raise

    def _doc_in_date_window(self, judgment_date: Optional[str]) -> bool:
        """Check whether a parsed judgment date falls within configured bounds."""
        if not judgment_date:
            return True
        parsed = self._parse_judgment_date(judgment_date)
        if not parsed:
            return True
        if self.config.date_from:
            try:
                lower = datetime.strptime(self.config.date_from, "%Y-%m-%d").date()
                if parsed < lower:
                    return False
            except ValueError:
                logger.warning("Invalid date_from value: %s", self.config.date_from)
        if self.config.date_to:
            try:
                upper = datetime.strptime(self.config.date_to, "%Y-%m-%d").date()
                if parsed > upper:
                    return False
            except ValueError:
                logger.warning("Invalid date_to value: %s", self.config.date_to)
        return True

    @staticmethod
    def _parse_judgment_date(judgment_date: str):
        """Parse a judgment date string into a date object."""
        cleaned = judgment_date.replace(",", "").strip()
        for fmt in ("%d %B %Y", "%d %b %Y", "%Y-%m-%d"):
            try:
                return datetime.strptime(cleaned, fmt).date()
            except ValueError:
                continue
        return None

    def scrape_document(
        self,
        doc_id: str,
        court_folder: Optional[str] = None,
        year_folder: Optional[str] = None,
        page=None,
    ) -> Optional[DocumentData]:
        """Fetch a single document, parse content, download PDF, and save."""
        doc_key = f"doc:{doc_id}"
        self.storage.enqueue_item("doc", doc_key, {"doc_id": doc_id})

        try:
            pdf_dir = self.storage.get_doc_dir(doc_id, court_folder, year_folder)
            doc_data = self.doc_parser.fetch_and_parse_document(
                doc_id=doc_id,
                download_pdf=self.config.storage.save_pdf,
                pdf_save_dir=pdf_dir,
                save_raw_html=self.config.storage.save_raw_html,
                page=page,
            )

            if not doc_data:
                self.storage.mark_queue_item(doc_key, "failed", "Parser returned None")
                return None

            if not self._doc_in_date_window(doc_data.judgment_date):
                logger.info("Doc %s outside requested date window, skipping save.", doc_data.doc_id)
                self.storage.mark_queue_item(doc_key, "completed")
                return None

            # Persist to disk and SQLite
            self.storage.save_document(
                doc_data=doc_data,
                court_folder=court_folder,
                year_folder=year_folder,
            )
            self.storage.mark_queue_item(doc_key, "completed")
            return doc_data

        except Exception as e:
            logger.error("Error scraping doc %s: %s", doc_id, e)
            self.storage.mark_queue_item(doc_key, "failed", str(e))
            return None
