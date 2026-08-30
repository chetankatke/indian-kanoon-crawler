"""Indian Kanoon Web Crawler & Legal AI Research Engine powered by CloakBrowser.

DISCLAIMER: This project is strictly for educational, academic, and research purposes only.
Please respect website terms of service and rate limits.
"""

from .config import CrawlerConfig, BrowserConfig, StorageConfig
from .browser import BrowserManager
from .crawler import IndianKanoonCrawler
from .hierarchy import HierarchyExplorer
from .search import SearchScraper
from .doc_parser import DocumentParser, DocumentData
from .storage import StorageManager

__all__ = [
    "CrawlerConfig",
    "BrowserConfig",
    "StorageConfig",
    "BrowserManager",
    "IndianKanoonCrawler",
    "HierarchyExplorer",
    "SearchScraper",
    "DocumentParser",
    "DocumentData",
    "StorageManager",
]
