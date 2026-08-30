"""Indian Kanoon hierarchy explorer (/browse/ categories, courts, years, and months)."""

import logging
import re
from typing import Dict, List, Optional
from urllib.parse import urljoin
from bs4 import BeautifulSoup
from pydantic import BaseModel
from playwright.sync_api import Page

from .browser import BrowserManager

logger = logging.getLogger(__name__)


class CourtInfo(BaseModel):
    """Information about a court/tribunal in Indian Kanoon."""
    court_id: str
    name: str
    category: str
    url: str


class YearInfo(BaseModel):
    """Information about a year under a specific court."""
    court_id: str
    year: int
    doc_count: int
    url: str


class MonthInfo(BaseModel):
    """Information about a specific month search query."""
    court_id: str
    year: int
    month_name: str
    search_query: str
    search_url: str


class HierarchyExplorer:
    """Explores and indexes Indian Kanoon's browse taxonomy."""

    def __init__(self, browser_mgr: BrowserManager, base_url: str = "https://indiankanoon.org"):
        self.browser_mgr = browser_mgr
        self.base_url = base_url.rstrip("/")

    def get_all_courts(self, page: Optional[Page] = None) -> List[CourtInfo]:
        """Fetch and parse all courts and tribunals from /browse/."""
        browse_url = f"{self.base_url}/browse/"

        def parse(pg: Page) -> List[CourtInfo]:
            if not self.browser_mgr.goto_url(pg, browse_url):
                logger.error("Failed to load %s", browse_url)
                return []

            soup = BeautifulSoup(pg.content(), "html.parser")
            table = soup.find("table", class_="browsecat")
            if not table:
                logger.warning("Could not find table.browsecat on /browse/")
                return []

            courts: List[CourtInfo] = []
            current_category = "General"

            for tr in table.find_all("tr"):
                if "cathead" in tr.get("class", []):
                    current_category = tr.get_text(strip=True)
                    continue

                for td in tr.find_all("td"):
                    link = td.find("a")
                    if link and link.get("href"):
                        href = link["href"].strip()
                        name = link.get_text(strip=True)
                        match = re.search(r"^/browse/([a-zA-Z0-9_-]+)/?$", href)
                        if match:
                            court_id = match.group(1)
                            full_url = urljoin(self.base_url, href)
                            courts.append(
                                CourtInfo(
                                    court_id=court_id,
                                    name=name,
                                    category=current_category,
                                    url=full_url,
                                )
                            )
            return courts

        if page:
            return parse(page)
        with self.browser_mgr.page() as pg:
            return parse(pg)

    def get_court_years(self, court_id: str, page: Optional[Page] = None) -> List[YearInfo]:
        """Fetch available years and document counts for a court (/browse/<court_id>/)."""
        court_url = f"{self.base_url}/browse/{court_id}/"

        def parse(pg: Page) -> List[YearInfo]:
            if not self.browser_mgr.goto_url(pg, court_url):
                logger.error("Failed to load %s", court_url)
                return []

            soup = BeautifulSoup(pg.content(), "html.parser")
            years: List[YearInfo] = []

            for div in soup.find_all("div", class_="browselist"):
                link = div.find("a")
                if not link or not link.get("href"):
                    continue

                href = link["href"].strip()
                match = re.search(r"^/browse/[^/]+/(\d{4})/?$", href)
                if not match:
                    continue

                year_num = int(match.group(1))
                full_url = urljoin(self.base_url, href)

                # Extract count from parent text: e.g. "1950 (61)"
                text = div.get_text(strip=True)
                count_match = re.search(r"\((\d+)\)", text)
                count = int(count_match.group(1)) if count_match else 0

                years.append(
                    YearInfo(
                        court_id=court_id,
                        year=year_num,
                        doc_count=count,
                        url=full_url,
                    )
                )

            years.sort(key=lambda y: y.year)
            return years

        if page:
            return parse(page)
        with self.browser_mgr.page() as pg:
            return parse(pg)

    def get_year_months(self, court_id: str, year: int, page: Optional[Page] = None) -> List[MonthInfo]:
        """Fetch month search queries for a court year (/browse/<court_id>/<year>/)."""
        year_url = f"{self.base_url}/browse/{court_id}/{year}/"

        def parse(pg: Page) -> List[MonthInfo]:
            if not self.browser_mgr.goto_url(pg, year_url):
                logger.error("Failed to load %s", year_url)
                return []

            soup = BeautifulSoup(pg.content(), "html.parser")
            months: List[MonthInfo] = []

            # Check individual month entries in .browselist
            for div in soup.find_all("div", class_="browselist"):
                link = div.find("a")
                if not link or not link.get("href"):
                    continue

                href = link["href"].strip()
                month_name = link.get_text(strip=True)

                # Extract formInput from search URL
                search_url = urljoin(self.base_url, href)
                query_match = re.search(r"formInput=([^&]+)", href)
                search_query = query_match.group(1) if query_match else ""

                months.append(
                    MonthInfo(
                        court_id=court_id,
                        year=year,
                        month_name=month_name,
                        search_query=search_query,
                        search_url=search_url,
                    )
                )

            return months

        if page:
            return parse(page)
        with self.browser_mgr.page() as pg:
            return parse(pg)
