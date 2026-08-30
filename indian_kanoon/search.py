"""Indian Kanoon search results and pagination scraper."""

import logging
import re
from typing import Generator, List, Optional
from urllib.parse import quote_plus, urljoin
from bs4 import BeautifulSoup
from pydantic import BaseModel
from playwright.sync_api import Page

from .browser import BrowserManager

logger = logging.getLogger(__name__)


class SearchResultItem(BaseModel):
    """A single document search result item."""
    doc_id: str
    title: str
    court: Optional[str] = None
    cites_count: int = 0
    cited_by_count: int = 0
    headline: Optional[str] = None
    url: str


class SearchScraper:
    """Handles searching, result extraction, and pagination across Indian Kanoon."""

    def __init__(self, browser_mgr: BrowserManager, base_url: str = "https://indiankanoon.org"):
        self.browser_mgr = browser_mgr
        self.base_url = base_url.rstrip("/")

    def build_search_url(self, query: str, page_num: int = 0) -> str:
        """Construct a paginated search URL."""
        encoded_query = quote_plus(query)
        if page_num > 0:
            return f"{self.base_url}/search/?formInput={encoded_query}&pagenum={page_num}"
        return f"{self.base_url}/search/?formInput={encoded_query}"

    def parse_search_page(self, page: Page) -> List[SearchResultItem]:
        """Extract all search result items from currently loaded search page."""
        soup = BeautifulSoup(page.content(), "html.parser")
        items: List[SearchResultItem] = []

        articles = soup.find_all("article", class_="result")
        if not articles:
            # Fallback for older layouts
            articles = soup.find_all("div", class_="result")

        for article in articles:
            title_tag = article.find(["h4", "div"], class_="result_title")
            if not title_tag:
                continue

            link = title_tag.find("a")
            if not link or not link.get("href"):
                continue

            title = link.get_text(strip=True)
            href = link["href"].strip()

            # Extract doc_id from /doc/<id>/ or /docfragment/<id>/
            doc_id_match = re.search(r"/(?:doc|docfragment)/(\d+)/", href)
            if not doc_id_match:
                # Check citations / full doc link in article
                full_doc_link = article.find("a", href=re.compile(r"^/doc/\d+/"))
                if full_doc_link and full_doc_link.get("href"):
                    doc_id_match = re.search(r"/doc/(\d+)/", full_doc_link["href"])

            if not doc_id_match:
                continue

            doc_id = doc_id_match.group(1)
            doc_url = f"{self.base_url}/doc/{doc_id}/"

            # Court / Doc Source
            docsource_span = article.find(["span", "div"], class_="docsource")
            court = docsource_span.get_text(strip=True) if docsource_span else None

            # Citations
            cites_count = 0
            cited_by_count = 0
            for tag in article.find_all("a", class_="cite_tag"):
                text = tag.get_text(strip=True).lower()
                c_match = re.search(r"cites\s*(\d+)", text)
                if c_match:
                    cites_count = int(c_match.group(1))
                cb_match = re.search(r"cited\s*by\s*(\d+)", text)
                if cb_match:
                    cited_by_count = int(cb_match.group(1))

            # Headline snippet
            headline_div = article.find("div", class_="headline")
            headline = headline_div.get_text(strip=True) if headline_div else None

            items.append(
                SearchResultItem(
                    doc_id=doc_id,
                    title=title,
                    court=court,
                    cites_count=cites_count,
                    cited_by_count=cited_by_count,
                    headline=headline,
                    url=doc_url,
                )
            )

        return items

    def iterate_search_results(
        self,
        query: str,
        max_pages: Optional[int] = None,
        start_page: int = 0,
        delay_min: float = 1.0,
        delay_max: float = 3.0,
        page_state_callback=None,
    ) -> Generator[SearchResultItem, None, None]:
        """Iterate through search results across all paginated pages."""
        page_num = max(0, start_page)
        seen_ids = set()

        with self.browser_mgr.page() as page:
            while True:
                if max_pages is not None and page_num >= max_pages:
                    logger.info("Reached maximum requested pages (%d) for query '%s'", max_pages, query)
                    break

                search_url = self.build_search_url(query, page_num=page_num)
                logger.info("Scraping search page %d: %s", page_num, search_url)

                if not self.browser_mgr.goto_url(page, search_url):
                    logger.warning("Failed to load search page %d for '%s'", page_num, query)
                    break

                items = self.parse_search_page(page)
                if not items:
                    logger.info("No items found on page %d for '%s'. Ending pagination.", page_num, query)
                    break

                new_items_found = False
                for item in items:
                    if item.doc_id not in seen_ids:
                        seen_ids.add(item.doc_id)
                        new_items_found = True
                        yield item

                if not new_items_found:
                    logger.info("No new unique items on page %d. Reached end of results.", page_num)
                    if page_state_callback:
                        page_state_callback(page_num, ended=True)
                    break

                if page_state_callback:
                    page_state_callback(page_num, ended=False)
                page_num += 1
                self.browser_mgr.sleep_random(delay_min, delay_max)
