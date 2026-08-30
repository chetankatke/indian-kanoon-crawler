"""Proxy list fetching and validation utilities."""

from __future__ import annotations

import logging
import random
import re
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from typing import Iterable, List, Optional

import httpx

logger = logging.getLogger(__name__)

DEFAULT_PROXY_LIST_URL = "https://raw.githubusercontent.com/iplocate/free-proxy-list/main/all-proxies.txt"
TEST_URL = "https://api.iplocate.io/ip"


@dataclass(frozen=True)
class ProxyCandidate:
    """A normalized proxy candidate."""

    raw: str
    scheme: str
    host: str
    port: int

    @property
    def url(self) -> str:
        return f"{self.scheme}://{self.host}:{self.port}"


def fetch_proxy_list(url: str = DEFAULT_PROXY_LIST_URL, timeout: float = 20.0) -> List[str]:
    """Fetch the raw proxy list file from GitHub."""
    logger.info("Fetching proxy list from %s", url)
    resp = httpx.get(url, timeout=timeout, follow_redirects=True)
    resp.raise_for_status()
    proxies = []
    for line in resp.text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        proxies.append(line)
    return proxies


def parse_proxy(proxy: str) -> Optional[ProxyCandidate]:
    """Parse a proxy string in scheme://host:port format."""
    m = re.match(r"^(?P<scheme>https?|socks4|socks5)://(?P<host>[^:/\s]+):(?P<port>\d+)$", proxy.strip(), re.I)
    if not m:
        return None
    return ProxyCandidate(
        raw=proxy.strip(),
        scheme=m.group("scheme").lower(),
        host=m.group("host"),
        port=int(m.group("port")),
    )


def validate_proxy(proxy: str, timeout: float = 10.0) -> bool:
    """Validate a proxy by checking that it can reach the IPLocate IP endpoint."""
    parsed = parse_proxy(proxy)
    if not parsed:
        return False

    try:
        with httpx.Client(proxy=parsed.url, timeout=timeout, follow_redirects=True) as client:
            resp = client.get(TEST_URL)
            if resp.status_code != 200:
                return False
            body = resp.text.strip()
            return bool(body)
    except Exception as e:
        logger.debug("Proxy validation failed for %s: %s", proxy, e)
        return False


def fetch_and_validate_proxies(
    url: str = DEFAULT_PROXY_LIST_URL,
    limit: Optional[int] = 10,
    shuffle: bool = True,
    timeout: float = 4.0,
    max_workers: int = 8,
    first_valid_only: bool = True,
) -> List[str]:
    """Fetch proxy candidates and return a validated subset."""
    candidates = [p for p in (parse_proxy(p) for p in fetch_proxy_list(url=url)) if p is not None]
    if shuffle:
        random.shuffle(candidates)

    validated: List[str] = []

    # Validate in parallel so we can get a usable proxy quickly.
    with ThreadPoolExecutor(max_workers=max_workers) as executor:
        future_map = {executor.submit(validate_proxy, candidate.url, timeout): candidate.url for candidate in candidates}
        for future in as_completed(future_map):
            proxy_url = future_map[future]
            try:
                if future.result():
                    validated.append(proxy_url)
                    if first_valid_only:
                        for pending in future_map:
                            pending.cancel()
                        break
                    if limit is not None and len(validated) >= limit:
                        break
            except Exception as e:
                logger.debug("Proxy validation errored for %s: %s", proxy_url, e)

    return validated


def choose_proxy(proxies: Iterable[str]) -> Optional[str]:
    """Choose a random proxy from a sequence."""
    items = [p for p in proxies if p]
    if not items:
        return None
    return random.choice(items)
