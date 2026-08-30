"""Configuration settings for Indian Kanoon Crawler."""

from pathlib import Path
from datetime import date
from typing import List, Optional
from pydantic import BaseModel, Field


class BrowserConfig(BaseModel):
    """Configuration for CloakBrowser stealth engine."""
    headless: bool = Field(default=True, description="Run Chromium in headless mode")
    humanize: bool = Field(default=True, description="Enable human-like cursor, typing, and scrolling")
    human_preset: str = Field(default="default", description="Human preset: 'default' or 'careful'")
    proxy: Optional[str] = Field(default=None, description="Proxy URL (HTTP or SOCKS5)")
    proxy_source_url: Optional[str] = Field(default=None, description="URL to a raw proxy list file")
    proxy_validate: bool = Field(default=False, description="Validate proxy source entries before use")
    proxy_pool_size: int = Field(default=5, description="How many validated proxies to fetch from a source list")
    proxy_cache_path: Optional[Path] = Field(default=None, description="Path to a cached validated proxy for the next run")
    proxy_background_refresh: bool = Field(default=True, description="Refresh proxy cache in the background without blocking browser startup")
    geoip: bool = Field(default=False, description="Auto-detect timezone and locale from proxy IP")
    license_key: Optional[str] = Field(default=None, description="CloakBrowser Pro license key (if any)")
    persistent_profile_dir: Optional[str] = Field(default=None, description="Directory for persistent browser profile")
    timezone: Optional[str] = Field(default=None, description="IANA timezone (e.g. 'Asia/Kolkata')")
    locale: Optional[str] = Field(default=None, description="BCP 47 locale (e.g. 'en-IN')")
    browser_version: Optional[str] = Field(default=None, description="Specific CloakBrowser binary version")
    release_channel: Optional[str] = Field(default=None, description="Release channel ('stable', 'beta', etc.)")
    extra_args: Optional[List[str]] = Field(default=None, description="Extra Chromium CLI launch arguments")
    timeout_ms: int = Field(default=30000, description="Navigation timeout in milliseconds")
    stealth_args: bool = Field(default=True, description="Use default stealth launch arguments")


class StorageConfig(BaseModel):
    """Configuration for storage and downloads."""
    output_dir: Path = Field(default=Path("./data"), description="Base output directory")
    db_path: Optional[Path] = Field(default=None, description="Path to SQLite database file")
    save_pdf: bool = Field(default=True, description="Download and save official PDFs if available")
    save_raw_html: bool = Field(default=False, description="Save original raw HTML of documents")
    save_text: bool = Field(default=True, description="Save clean judgment plain text")
    save_markdown: bool = Field(default=True, description="Save clean judgment markdown")
    save_json: bool = Field(default=True, description="Save structured metadata JSON")
    organize_by_judgment_date: bool = Field(default=False, description="Store documents under year/month/day folders using the parsed judgment date")
    organize_by_judgment_month: bool = Field(default=False, description="Store documents under year/month folders using the parsed judgment date")

    def model_post_init(self, __context):
        if self.db_path is None:
            self.db_path = self.output_dir / "crawler.sqlite"


class CrawlerConfig(BaseModel):
    """Main crawler configuration."""
    base_url: str = Field(default="https://indiankanoon.org", description="Base URL of Indian Kanoon")
    courts: List[str] = Field(default_factory=list, description="Target court IDs (e.g. ['supremecourt', 'delhi'])")
    start_year: Optional[int] = Field(default=None, description="Start year filter")
    end_year: Optional[int] = Field(default=None, description="End year filter")
    date_from: Optional[str] = Field(default=None, description="Start date filter in YYYY-MM-DD format")
    date_to: Optional[str] = Field(default=None, description="End date filter in YYYY-MM-DD format")
    months: List[int] = Field(default_factory=list, description="Month numbers (1-12) to crawl")
    query: Optional[str] = Field(default=None, description="Custom search query (e.g. 'section 302 IPC')")
    max_docs: Optional[int] = Field(default=None, description="Maximum total documents to download")
    max_pages_per_query: Optional[int] = Field(default=None, description="Max search result pages per query")
    workers: int = Field(default=1, description="Number of concurrent worker crawlers for search queries")
    delay_min: float = Field(default=1.0, description="Minimum random delay in seconds between requests")
    delay_max: float = Field(default=3.0, description="Maximum random delay in seconds between requests")
    browser: BrowserConfig = Field(default_factory=BrowserConfig)
    storage: StorageConfig = Field(default_factory=StorageConfig)
    resume: bool = Field(default=True, description="Resume from previous checkpoint in database")
