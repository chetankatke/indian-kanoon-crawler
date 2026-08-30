"""CloakBrowser manager and page interaction utilities."""

import logging
import random
import re
import time
import json
from threading import Thread
from typing import Optional, Tuple
from contextlib import contextmanager
from pathlib import Path

from cloakbrowser import launch, launch_persistent_context
from playwright.sync_api import Browser, BrowserContext, Page, Download, Error as PlaywrightError

from .config import BrowserConfig
from .proxy_utils import choose_proxy, fetch_and_validate_proxies, fetch_proxy_list, validate_proxy

logger = logging.getLogger(__name__)


class BrowserManager:
    """Manages CloakBrowser stealth browser instances and page interactions."""

    def __init__(self, config: BrowserConfig):
        self.config = config
        self.browser: Optional[Browser] = None
        self.context: Optional[BrowserContext] = None
        self.active_proxy: Optional[str] = None
        self._proxy_fallback_used = False
        self.proxy_blocked = False

    def start(self) -> Tuple[Optional[Browser], BrowserContext]:
        """Launch stealth Chromium browser with CloakBrowser patches."""
        # Mask proxy credentials in logs for security
        display_proxy = None
        if self.config.proxy:
            display_proxy = re.sub(r"://([^:@]+):([^@]+)@", "://***:***@", self.config.proxy)

        logger.info(
            "Launching CloakBrowser (headless=%s, humanize=%s, preset=%s, proxy=%s)...",
            self.config.headless,
            self.config.humanize,
            self.config.human_preset,
            display_proxy or "None",
        )

        kwargs = {
            "headless": self.config.headless,
            "humanize": self.config.humanize,
            "human_preset": self.config.human_preset,
            "stealth_args": self.config.stealth_args,
        }

        if self.config.timezone:
            kwargs["timezone"] = self.config.timezone
        if self.config.locale:
            kwargs["locale"] = self.config.locale
        if self.config.browser_version:
            kwargs["browser_version"] = self.config.browser_version
        if self.config.release_channel:
            kwargs["release_channel"] = self.config.release_channel
        if self.config.extra_args:
            kwargs["args"] = self.config.extra_args

        if self.config.proxy:
            kwargs["proxy"] = self.config.proxy
            kwargs["geoip"] = self.config.geoip
            self.active_proxy = self.config.proxy
        elif self.config.proxy_source_url:
            cached = self._load_cached_proxy()
            if cached:
                kwargs["proxy"] = cached
                kwargs["geoip"] = self.config.geoip
                self.active_proxy = cached
                logger.info("Using cached proxy from previous run.")

        if self.config.license_key:
            kwargs["license_key"] = self.config.license_key

        if self.config.persistent_profile_dir:
            self.context = launch_persistent_context(
                self.config.persistent_profile_dir,
                **kwargs,
            )
            self.browser = None
        else:
            self.browser = launch(**kwargs)
            self.context = self.browser.new_context(
                viewport={"width": 1280, "height": 800},
                user_agent=(
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36"
                ),
            )

        self.context.set_default_timeout(self.config.timeout_ms)
        if self.config.proxy_source_url and self.config.proxy_background_refresh:
            self._start_background_proxy_refresh()
        return self.browser, self.context

    @staticmethod
    def get_stealth_info() -> dict:
        """Return diagnostic information about CloakBrowser and stealth binaries."""
        import cloakbrowser
        info = {
            "package_version": getattr(cloakbrowser, "__version__", "unknown"),
            "chromium_version": getattr(cloakbrowser, "CHROMIUM_VERSION", "unknown"),
        }
        try:
            info["binary"] = cloakbrowser.binary_info()
        except Exception as e:
            info["binary"] = {"error": str(e)}
        try:
            info["update_available"] = cloakbrowser.check_for_update()
        except Exception as e:
            info["update_available"] = None
        return info

    def _resolve_proxy_from_source(self) -> Optional[str]:
        """Fetch a proxy list and choose a usable proxy."""
        try:
            if self.config.proxy_validate:
                proxies = fetch_and_validate_proxies(
                    url=self.config.proxy_source_url,
                    limit=1,
                    shuffle=True,
                    timeout=3.0,
                    max_workers=min(8, max(1, self.config.proxy_pool_size)),
                    first_valid_only=True,
                )
                return choose_proxy(proxies)
            proxies = fetch_proxy_list(self.config.proxy_source_url)
            for proxy in proxies[: max(1, self.config.proxy_pool_size)]:
                if validate_proxy(proxy, timeout=3.0):
                    return proxy
            return None
        except Exception as e:
            logger.warning("Failed to resolve proxy from source list: %s", e)
            return None

    def _load_cached_proxy(self) -> Optional[str]:
        """Load a cached proxy URL for the next run."""
        if not self.config.proxy_cache_path:
            return None
        path = Path(self.config.proxy_cache_path)
        if not path.exists():
            return None
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            proxy = data.get("proxy")
            if proxy:
                return proxy
        except Exception as e:
            logger.debug("Failed to load cached proxy: %s", e)
        return None

    def _save_cached_proxy(self, proxy: str):
        """Persist a proxy for the next run."""
        if not self.config.proxy_cache_path:
            return
        try:
            path = Path(self.config.proxy_cache_path)
            if not proxy:
                if path.exists():
                    path.unlink()
                return
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps({"proxy": proxy}, indent=2), encoding="utf-8")
        except Exception as e:
            logger.debug("Failed to save cached proxy: %s", e)

    def _start_background_proxy_refresh(self):
        """Refresh proxy cache asynchronously without blocking browser startup."""
        def runner():
            try:
                proxy = self._resolve_proxy_from_source()
                if proxy:
                    self._save_cached_proxy(proxy)
                    logger.info("Background proxy refresh complete.")
                else:
                    logger.info("Background proxy refresh found no valid proxy.")
            except Exception as e:
                logger.debug("Background proxy refresh failed: %s", e)

        thread = Thread(target=runner, daemon=True)
        thread.start()

    def close(self):
        """Close browser and context cleanly."""
        try:
            if self.context:
                self.context.close()
            if self.browser:
                self.browser.close()
        except Exception as e:
            logger.debug("Error while closing browser: %s", e)
        finally:
            self.context = None
            self.browser = None

    def restart_without_proxy(self):
        """Restart the browser with proxy settings disabled for the current run."""
        logger.warning("Restarting browser without proxy after block/stale proxy detection.")
        self.close()
        self.config.proxy = None
        self.config.proxy_source_url = None
        self.config.proxy_validate = False
        self.config.proxy_background_refresh = False
        self.active_proxy = None
        self.proxy_blocked = False
        self.start()

    @contextmanager
    def page(self):
        """Context manager yielding a new page, auto-closing it after use."""
        if not self.context:
            self.start()
        pg = self.context.new_page()
        try:
            yield pg
        finally:
            try:
                pg.close()
            except Exception:
                pass

    def goto_url(
        self,
        page: Page,
        url: str,
        max_retries: int = 3,
        wait_until: str = "domcontentloaded",
    ) -> bool:
        """Navigate to URL with retry logic, Cloudflare check, and backoff."""
        for attempt in range(1, max_retries + 1):
            try:
                logger.debug("Navigating to %s (attempt %d/%d)", url, attempt, max_retries)
                response = page.goto(url, wait_until=wait_until)

                # Check if Cloudflare or bot challenge is presented
                if self._is_challenge_page(page):
                    logger.warning("Detected challenge/block on %s. Waiting for humanize resolver...", url)
                    page.wait_for_timeout(3000)

                if response and response.status >= 400:
                    logger.warning("HTTP status %d for %s", response.status, url)
                    if response.status == 429:
                        # Rate limited, back off longer
                        sleep_s = 5 * attempt + random.uniform(1, 3)
                        logger.warning("Rate limited (429). Sleeping for %.1fs...", sleep_s)
                        time.sleep(sleep_s)
                        continue
                    if response.status in (403, 401) and self.active_proxy:
                        logger.warning("Proxy appears blocked for %s. Marking proxy as stale.", url)
                        self.proxy_blocked = True
                        self._save_cached_proxy("")  # clear cache so next run can refresh

                return True
            except PlaywrightError as e:
                logger.warning("Playwright error navigating to %s: %s (attempt %d)", url, e, attempt)
                time.sleep(2 * attempt)
            except Exception as e:
                logger.warning("Unexpected error navigating to %s: %s (attempt %d)", url, e, attempt)
                time.sleep(2 * attempt)

        logger.error("Failed to load %s after %d attempts", url, max_retries)
        return False

    def download_file(
        self,
        page: Page,
        trigger_action,
        timeout_ms: int = 45000,
    ) -> Optional[Download]:
        """Trigger an action that initiates a file download and return the Download object."""
        try:
            with page.expect_download(timeout=timeout_ms) as download_info:
                trigger_action()
            return download_info.value
        except Exception as e:
            logger.debug("Download not triggered or timed out: %s", e)
            return None

    def sleep_random(self, delay_min: float = 1.0, delay_max: float = 3.0):
        """Randomized sleep to mimic natural human reading pauses and prevent IP throttling."""
        sleep_duration = random.uniform(delay_min, delay_max)
        time.sleep(sleep_duration)

    @staticmethod
    def _is_challenge_page(page: Page) -> bool:
        """Check if current page is a Cloudflare Turnstile / anti-bot interstitial."""
        try:
            content = page.content().lower()
            return "just a moment..." in content or "turnstile" in content or "cf-chl-widget" in content
        except Exception:
            return False
