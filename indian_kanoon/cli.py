"""Rich CLI interface for Indian Kanoon crawler."""

import argparse
import logging
import sys
from pathlib import Path
from rich.console import Console
from rich.table import Table
from rich.panel import Panel
from rich.logging import RichHandler

from .config import CrawlerConfig, BrowserConfig, StorageConfig
from .browser import BrowserManager
from .crawler import IndianKanoonCrawler
from .hierarchy import HierarchyExplorer
from .storage import StorageManager
from .ai_research import LegalResearchEngine
from .proxy_utils import fetch_and_validate_proxies, fetch_proxy_list

console = Console()


def setup_logging(verbose: bool = False):
    """Configure rich logging."""
    level = logging.DEBUG if verbose else logging.INFO
    logging.basicConfig(
        level=level,
        format="%(message)s",
        datefmt="[%X]",
        handlers=[RichHandler(console=console, rich_tracebacks=True, show_path=False)],
    )


def handle_browse(args):
    """Handle 'browse' command: inspect categories, courts, or years."""
    browser_cfg = BrowserConfig(headless=args.headless)
    browser_mgr = BrowserManager(browser_cfg)
    hierarchy = HierarchyExplorer(browser_mgr)

    with browser_mgr.page() as page:
        if args.court:
            console.print(f"[bold cyan]Fetching available years for court: {args.court}...[/bold cyan]")
            years = hierarchy.get_court_years(args.court, page=page)
            if not years:
                console.print(f"[bold red]No years found for court '{args.court}'[/bold red]")
                return

            table = Table(title=f"Indian Kanoon - Available Years for '{args.court}'")
            table.add_column("Year", style="cyan", justify="right")
            table.add_column("Documents Count", style="green", justify="right")
            table.add_column("URL", style="magenta")

            total_docs = 0
            for y in years:
                table.add_row(str(y.year), f"{y.doc_count:,}", y.url)
                total_docs += y.doc_count

            console.print(table)
            console.print(f"[bold green]Total indexed judgments across {len(years)} years: {total_docs:,}[/bold green]")
        else:
            console.print("[bold cyan]Fetching all court categories and courts from /browse/...[/bold cyan]")
            courts = hierarchy.get_all_courts(page=page)
            if not courts:
                console.print("[bold red]Failed to retrieve courts list.[/bold red]")
                return

            table = Table(title="Indian Kanoon - Court Hierarchy (/browse/)")
            table.add_column("Category", style="yellow")
            table.add_column("Court ID", style="cyan bold")
            table.add_column("Court Name", style="white")
            table.add_column("URL", style="magenta")

            for c in courts:
                table.add_row(c.category, c.court_id, c.name, c.url)

            console.print(table)
            console.print(f"[bold green]Discovered {len(courts)} courts and tribunals.[/bold green]")


def handle_crawl(args):
    """Handle 'crawl' command."""
    # Resolve year filters
    start_year = args.start_year
    end_year = args.end_year
    if args.year:
        start_year = args.year
        end_year = args.year

    browser_cfg = BrowserConfig(
        headless=args.headless,
        humanize=not args.no_humanize,
        human_preset=getattr(args, "human_preset", "default"),
        timezone=getattr(args, "timezone", None),
        locale=getattr(args, "locale", None),
        proxy=args.proxy,
        proxy_source_url=args.proxy_source_url,
        proxy_validate=args.proxy_validate,
        proxy_pool_size=args.proxy_pool_size,
        proxy_cache_path=Path(args.output_dir) / "proxy-cache.json",
        proxy_background_refresh=True,
        geoip=args.geoip,
        license_key=args.license_key,
    )
    storage_cfg = StorageConfig(
        output_dir=Path(args.output_dir),
        save_pdf=not args.no_pdf and not args.html_only,
        save_raw_html=args.save_html or args.html_only,
        save_text=not args.html_only,
        save_markdown=not args.html_only,
        save_json=not args.html_only,
        organize_by_judgment_date=args.date_wise,
        organize_by_judgment_month=args.month_wise,
    )
    crawler_cfg = CrawlerConfig(
        courts=args.court or [],
        start_year=start_year,
        end_year=end_year,
        date_from=args.date_from,
        date_to=args.date_to,
        months=args.month or [],
        query=args.query,
        max_docs=args.limit,
        max_pages_per_query=args.max_pages,
        workers=args.workers,
        delay_min=args.delay_min,
        delay_max=args.delay_max,
        browser=browser_cfg,
        storage=storage_cfg,
        resume=not args.no_resume,
    )

    console.print(Panel.fit(
        f"[bold green]Starting Indian Kanoon Crawler (CloakBrowser Stealth)[/bold green]\n"
        f"Courts: {crawler_cfg.courts or 'All'}\n"
        f"Years: {start_year or 'Any'} - {end_year or 'Any'}\n"
        f"Date range: {args.date_from or 'Any'} - {args.date_to or 'Any'}\n"
        f"Months: {crawler_cfg.months or 'All'}\n"
        f"Query: {crawler_cfg.query or 'None'}\n"
        f"Limit: {crawler_cfg.max_docs or 'Unlimited'}\n"
        f"Workers: {crawler_cfg.workers}\n"
        f"Download PDF: {storage_cfg.save_pdf}\n"
        f"HTML only: {args.html_only}\n"
        f"Date wise: {args.date_wise}\n"
        f"Month wise: {args.month_wise}\n"
        f"Output Dir: {storage_cfg.output_dir.resolve()}",
        title="Crawler Configuration",
    ))

    with IndianKanoonCrawler(crawler_cfg) as crawler:
        if crawler_cfg.query:
            count = crawler.crawl_search_query(crawler_cfg.query)
        else:
            count = crawler.crawl_browse()

        console.print(f"\n[bold green]✓ Crawl completed. Total documents scraped: {count}[/bold green]")
        stats = crawler.storage.get_stats()
        console.print(f"Total in Database: [bold cyan]{stats['total_documents']}[/bold cyan] documents ([bold magenta]{stats['total_pdfs']}[/bold magenta] PDFs)")


def handle_doc(args):
    """Handle scraping a single document by ID."""
    browser_cfg = BrowserConfig(headless=args.headless, humanize=True)
    storage_cfg = StorageConfig(
        output_dir=Path(args.output_dir),
        save_pdf=not args.no_pdf,
        save_raw_html=args.save_html,
    )
    crawler_cfg = CrawlerConfig(browser=browser_cfg, storage=storage_cfg)

    with IndianKanoonCrawler(crawler_cfg) as crawler:
        console.print(f"[bold cyan]Scraping single document: {args.doc_id}...[/bold cyan]")
        doc = crawler.scrape_document(doc_id=args.doc_id)
        if doc:
            console.print(Panel.fit(
                f"[bold]Title:[/bold] {doc.title}\n"
                f"[bold]Court:[/bold] {doc.court or 'N/A'}\n"
                f"[bold]Date:[/bold] {doc.judgment_date or 'N/A'}\n"
                f"[bold]Bench:[/bold] {doc.bench or 'N/A'}\n"
                f"[bold]Citations:[/bold] {doc.citations or 'N/A'}\n"
                f"[bold]PDF Downloaded:[/bold] {doc.pdf_downloaded} ({doc.pdf_filename or 'None'})\n"
                f"[bold]Text Length:[/bold] {len(doc.clean_text)} characters",
                title=f"Document {doc.doc_id}",
            ))
        else:
            console.print(f"[bold red]Failed to scrape document {args.doc_id}[/bold red]")


def handle_stats(args):
    """Handle 'stats' command to show storage statistics."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    stats = storage.get_stats()

    table = Table(title="Indian Kanoon Crawler Database Statistics")
    table.add_column("Metric", style="cyan")
    table.add_column("Value", style="green bold")

    table.add_row("Total Scraped Documents", f"{stats['total_documents']:,}")
    table.add_row("Total Downloaded PDFs", f"{stats['total_pdfs']:,}")
    table.add_row("Database Location", str(storage.db_path.resolve()))
    table.add_row("Queue Completed", str(stats['queue'].get('completed', 0)))
    table.add_row("Queue Failed", str(stats['queue'].get('failed', 0)))
    table.add_row("Queue Pending", str(stats['queue'].get('pending', 0)))
    table.add_row("Manifests Completed", str(stats['manifests'].get('completed', 0)))
    table.add_row("Manifests Failed", str(stats['manifests'].get('failed', 0)))
    table.add_row("Manifests Pending", str(stats['manifests'].get('pending', 0)))

    console.print(table)

    if stats["top_courts"]:
        c_table = Table(title="Top Courts by Scraped Documents")
        c_table.add_column("Court", style="yellow")
        c_table.add_column("Documents Count", style="magenta bold", justify="right")
        for court, cnt in stats["top_courts"].items():
            c_table.add_row(court or "Unknown", f"{cnt:,}")
        console.print(c_table)


def handle_search_local(args):
    """Handle searching local SQLite FTS5 database."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    results = storage.search_local_docs(
        args.query,
        limit=args.limit,
        court=args.court,
        year=args.year,
        date_from=args.date_from,
        date_to=args.date_to,
    )

    if not results:
        console.print(f"[bold yellow]No local matches found for query:[/bold yellow] '{args.query}'")
        return

    table = Table(title=f"Local Search Results for '{args.query}' ({len(results)} matches)")
    table.add_column("Doc ID", style="cyan bold", justify="right")
    table.add_column("Court", style="yellow")
    table.add_column("Date", style="magenta")
    table.add_column("Title & Matched Snippet", style="white")

    for r in results:
        table.add_row(
            r["doc_id"],
            r["court"] or "N/A",
            r["judgment_date"] or "N/A",
            f"[bold]{r['title']}[/bold]\n{r['matched_snippet']}",
        )

    console.print(table)


def handle_export(args):
    """Handle exporting database to JSONL or CSV."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    out_file = Path(args.output_file)
    if args.format == "csv":
        count = storage.export_csv(out_file)
    else:
        count = storage.export_jsonl(out_file)
    console.print(f"[bold green]Successfully exported {count:,} documents to {out_file.resolve()}[/bold green]")


def handle_audit(args):
    """Run a lightweight integrity audit over stored artifacts."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    report = storage.audit_integrity()

    table = Table(title="Integrity Audit")
    table.add_column("Metric", style="cyan")
    table.add_column("Value", style="green bold")
    table.add_row("Documents", str(report["documents"]))
    table.add_row("Missing Files", str(report["missing_files"]))
    table.add_row("Missing PDFs", str(report["missing_pdfs"]))
    console.print(table)


def handle_dev_reset(args):
    """Delete the crawl corpus and database for a clean dev test run."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    result = storage.reset_storage()

    table = Table(title="Dev Reset Complete")
    table.add_column("Item", style="cyan")
    table.add_column("Status", style="green bold")
    table.add_row("Output Directory", "Removed" if result["removed_output"] else "Kept")
    table.add_row("Database", "Removed" if result["removed_db"] else "Kept")
    table.add_row("Path", result["output_dir"])
    console.print(table)


def handle_proxy_fetch(args):
    """Fetch and optionally validate proxies from the configured source list."""
    if args.validate:
        proxies = fetch_and_validate_proxies(
            url=args.proxy_source_url,
            limit=args.limit,
            shuffle=not args.no_shuffle,
        )
    else:
        proxies = fetch_proxy_list(args.proxy_source_url)
        if args.limit:
            proxies = proxies[: args.limit]

    if not proxies:
        console.print("[bold yellow]No proxies returned.[/bold yellow]")
        return

    table = Table(title=f"Proxy List ({len(proxies)} entries)")
    table.add_column("Proxy", style="cyan")
    for proxy in proxies:
        table.add_row(proxy)
    console.print(table)


def handle_related_cases(args):
    """Show cases related through citation links."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    results = storage.get_related_cases(args.doc_id, limit=args.limit)

    if not results:
        console.print(f"[bold yellow]No related cases found for doc:[/bold yellow] {args.doc_id}")
        return

    table = Table(title=f"Related Cases for {args.doc_id} ({len(results)} matches)")
    table.add_column("Doc ID", style="cyan bold", justify="right")
    table.add_column("Court", style="yellow")
    table.add_column("Date", style="magenta")
    table.add_column("Title", style="white")

    for r in results:
        table.add_row(r.get("doc_id", ""), r.get("court", "N/A"), r.get("judgment_date", "N/A"), r.get("title", ""))
    console.print(table)


def handle_cloak_info(args):
    """Display CloakBrowser stealth engine diagnostic status and binary information."""
    info = BrowserManager.get_stealth_info()
    binary = info.get("binary", {})

    table = Table(title="🥷 CloakBrowser Stealth Engine Information", show_header=True)
    table.add_column("Property", style="cyan bold")
    table.add_column("Value", style="green")

    table.add_row("CloakBrowser Python Package", str(info.get("package_version", "N/A")))
    table.add_row("Patched Chromium Base", str(info.get("chromium_version", "N/A")))
    table.add_row("Binary Installed", "✓ Yes" if binary.get("installed") else "✗ No")
    table.add_row("Installed Binary Version", str(binary.get("version", "N/A")))
    table.add_row("Platform Architecture", str(binary.get("platform", "N/A")))
    table.add_row("License Tier", str(binary.get("tier", "free")).capitalize())
    table.add_row("Binary Path", str(binary.get("binary_path", "N/A")))
    table.add_row("Cache Directory", str(binary.get("cache_dir", "N/A")))

    update = info.get("update_available")
    if update:
        table.add_row("Upstream Update", f"[bold yellow]Update available: {update}[/bold yellow]")
    else:
        table.add_row("Upstream Update", "Up to date")

    console.print(table)
    console.print(Panel(
        "[bold]Active Anti-Bot Evasion Features:[/bold]\n"
        "• 71 C++ source-level fingerprint patches (navigator.webdriver, WebGL, AudioContext, Canvas, TLS/JA3)\n"
        "• Natural behavioral simulation (Bézier mouse trajectories, dynamic keystroke timing, organic scroll curves)\n"
        "• Cloudflare Turnstile & challenge page automatic resolution\n"
        "• Automatic GeoIP timezone & locale alignment\n"
        "• Session persistence & stealth profile caching",
        title="🛡️ Stealth Protections",
        border_style="green",
    ))
def handle_brief(args):
    """Generate and display a lawyer-ready case brief."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    doc = storage.get_document_data(args.doc_id)
    if not doc:
        console.print(f"[bold red]Document '{args.doc_id}' not found in local storage.[/bold red]")
        return

    engine = LegalResearchEngine()
    brief = engine.generate_case_brief(doc)

    console.print(Panel(
        f"[bold cyan]{brief.title}[/bold cyan]\n"
        f"[bold]Court:[/bold] {brief.court or 'N/A'}  |  [bold]Bench:[/bold] {brief.bench or 'N/A'}\n"
        f"[bold]Date:[/bold] {brief.judgment_date or 'N/A'}  |  [bold]Citations:[/bold] {brief.equivalent_citations or 'N/A'}\n"
        f"[bold]Disposition / Outcome:[/bold] [bold green]{brief.disposition}[/bold green]",
        title=f"⚖️ LEGAL CASE BRIEF: DOC #{brief.doc_id}",
        border_style="bright_blue",
    ))

    console.print(Panel(brief.executive_summary, title="📌 Executive Summary", border_style="cyan"))

    if brief.primary_topics or brief.acts_and_provisions:
        t_table = Table(title="🏛️ Legal Domains & Statutory Provisions", show_header=True)
        t_table.add_column("Primary Topics", style="magenta bold")
        t_table.add_column("Statutory Acts / Sections", style="yellow")
        t_table.add_row(
            ", ".join(brief.primary_topics) if brief.primary_topics else "General Law",
            ", ".join(brief.acts_and_provisions) if brief.acts_and_provisions else "Unspecified",
        )
        console.print(t_table)

    if brief.issues_framed:
        iss_table = Table(title="❓ Issues & Questions of Law", show_header=False)
        iss_table.add_column("#", style="cyan bold", justify="right", width=4)
        iss_table.add_column("Issue", style="white")
        for i, iss in enumerate(brief.issues_framed, 1):
            iss_table.add_row(str(i), iss)
        console.print(iss_table)

    if brief.ratio_decidendi:
        console.print(Panel(brief.ratio_decidendi, title="⚖️ Ratio Decidendi (Legal Principle)", border_style="green"))

    if brief.operative_order:
        console.print(Panel(brief.operative_order, title="🔨 Operative Order / Directions", border_style="bold green"))

    if brief.precedents_relied or brief.precedents_distinguished or brief.precedents_cited:
        p_table = Table(title="📚 Precedents & Authorities Analyzed")
        p_table.add_column("Category", style="cyan bold")
        p_table.add_column("Authorities", style="white")
        if brief.precedents_relied:
            p_table.add_row("[green]Relied Upon[/green]", "\n".join(f"• {p}" for p in brief.precedents_relied))
        if brief.precedents_distinguished:
            p_table.add_row("[red]Distinguished/Overruled[/red]", "\n".join(f"• {p}" for p in brief.precedents_distinguished))
        if brief.precedents_cited:
            p_table.add_row("Cited / Referred", "\n".join(f"• {p}" for p in brief.precedents_cited))
        console.print(p_table)

    if brief.representation:
        r_table = Table(title="👥 Appearances & Representation", show_header=False)
        r_table.add_column("Counsel / Advocate", style="white")
        for rep in brief.representation:
            r_table.add_row(f"• {rep}")
        console.print(r_table)


def handle_topics(args):
    """Classify a document into legal domains and topics."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    doc = storage.get_document_data(args.doc_id)
    if not doc:
        console.print(f"[bold red]Document '{args.doc_id}' not found in local storage.[/bold red]")
        return

    engine = LegalResearchEngine()
    topics = engine.classify_topics(doc)

    console.print(f"[bold cyan]Legal Domain Classification for Doc #{doc.doc_id}:[/bold cyan] [bold]{doc.title}[/bold]")

    if not topics:
        console.print("[bold yellow]No specialized legal domain identified (General / Procedural Law).[/bold yellow]")
        return

    table = Table(title="Classified Legal Domains")
    table.add_column("Legal Domain", style="cyan bold")
    table.add_column("Confidence", style="green bold", justify="right")
    table.add_column("Matched Keywords", style="magenta")
    table.add_column("Matched Acts", style="yellow")

    for t in topics:
        table.add_row(
            t.topic,
            f"{int(t.confidence * 100)}%",
            ", ".join(t.matched_keywords) if t.matched_keywords else "N/A",
            ", ".join(t.matched_acts) if t.matched_acts else "N/A",
        )
    console.print(table)


def handle_citation_lookup(args):
    """Search documents by exact legal citation."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    results = storage.lookup_by_citation(args.citation, limit=args.limit)

    if not results:
        console.print(f"[bold yellow]No documents matched citation:[/bold yellow] '{args.citation}'")
        return

    table = Table(title=f"Citation Matches for '{args.citation}' ({len(results)} matches)")
    table.add_column("Doc ID", style="cyan bold", justify="right")
    table.add_column("Court", style="yellow")
    table.add_column("Date", style="magenta")
    table.add_column("Citations", style="green")
    table.add_column("Title", style="white")

    for r in results:
        table.add_row(
            r["doc_id"],
            r["court"] or "N/A",
            r["judgment_date"] or "N/A",
            r["citations"] or "N/A",
            r["title"],
        )
    console.print(table)


def handle_similar(args):
    """Find conceptually similar judgments based on legal terminology and reasoning."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    target_doc = storage.get_document_data(args.doc_id)
    if not target_doc:
        console.print(f"[bold red]Document '{args.doc_id}' not found in local storage.[/bold red]")
        return

    console.print(f"[bold cyan]Searching similar judgments for doc #{target_doc.doc_id}:[/bold cyan] [bold]{target_doc.title}[/bold]")
    candidates = storage.get_all_documents(limit=500)

    engine = LegalResearchEngine()
    similar = engine.compute_document_similarity(target_doc, candidates, top_k=args.limit)

    if not similar:
        console.print("[bold yellow]No similar judgments found in database.[/bold yellow]")
        return

    table = Table(title=f"Most Similar Judgments to Doc #{target_doc.doc_id}")
    table.add_column("Doc ID", style="cyan bold", justify="right")
    table.add_column("Score", style="green bold", justify="right")
    table.add_column("Court", style="yellow")
    table.add_column("Key Shared Legal Concepts", style="magenta")
    table.add_column("Title", style="white")

    for cand, score, terms in similar:
        table.add_row(
            cand.doc_id,
            f"{score:.2f}",
            cand.court or "N/A",
            ", ".join(terms),
            cand.title,
        )
    console.print(table)


def handle_graph(args):
    """Display the incoming and outgoing citation graph network for a document."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    graph = storage.get_citation_graph(args.doc_id)

    root = graph["root"]
    console.print(Panel(
        f"[bold cyan]Case:[/bold cyan] {root.get('title')}\n"
        f"[bold]Court:[/bold] {root.get('court', 'N/A')}  |  [bold]Date:[/bold] {root.get('judgment_date', 'N/A')}\n"
        f"[bold]Outgoing Citations (Cases Cited):[/bold] [green bold]{graph['total_cites']}[/green bold]\n"
        f"[bold]Incoming Citations (Cited By):[/bold] [magenta bold]{graph['total_cited_by']}[/magenta bold]",
        title=f"🕸️ CITATION GRAPH NETWORK: DOC #{args.doc_id}",
        border_style="cyan",
    ))

    if graph["cites"]:
        c_table = Table(title=f"Outgoing Citations - Cases Cited by #{args.doc_id}")
        c_table.add_column("Doc ID", style="cyan bold", justify="right")
        c_table.add_column("Court", style="yellow")
        c_table.add_column("Title", style="white")
        for c in graph["cites"][:15]:
            c_table.add_row(c["doc_id"], c.get("court") or "N/A", c["title"])
        console.print(c_table)

    if graph["cited_by"]:
        cb_table = Table(title=f"Incoming Citations - Subsequent Cases Citing #{args.doc_id}")
        cb_table.add_column("Doc ID", style="cyan bold", justify="right")
        cb_table.add_column("Court", style="yellow")
        cb_table.add_column("Title", style="white")
        for cb in graph["cited_by"][:15]:
            cb_table.add_row(cb["doc_id"], cb.get("court") or "N/A", cb["title"])
        console.print(cb_table)


def handle_export_embeddings(args):
    """Export chunked corpus formatted for vector DB embeddings."""
    storage_cfg = StorageConfig(output_dir=Path(args.output_dir))
    storage = StorageManager(storage_cfg)
    out_file = Path(args.output_file)
    count = storage.export_embeddings_corpus(out_file, max_chunk_chars=args.chunk_size)
    console.print(f"[bold green]Successfully exported {count:,} embedding-ready chunks to {out_file.resolve()}[/bold green]")


def main():
    """Main CLI entrypoint."""
    parser = argparse.ArgumentParser(
        description="Stealth web crawler and AI Legal Research Platform for Indian Kanoon using CloakBrowser (Educational & Academic Research Use Only)"
    )
    parser.add_argument("-v", "--verbose", action="store_true", help="Enable verbose debug logging")
    subparsers = parser.add_subparsers(dest="command", help="Command to execute")

    # Command: browse
    browse_parser = subparsers.add_parser("browse", help="Explore courts and years taxonomy from /browse/")
    browse_parser.add_argument("-c", "--court", type=str, help="Court ID (e.g. 'supremecourt', 'delhi') to list available years")
    browse_parser.add_argument("--headless", action="store_true", default=True, help="Run headless")
    browse_parser.add_argument("--headed", action="store_false", dest="headless", help="Run headed browser window")

    # Command: crawl
    crawl_parser = subparsers.add_parser("crawl", help="Crawl Indian Kanoon by court, year, month or query")
    crawl_parser.add_argument("-c", "--court", action="append", help="Court ID to crawl (can specify multiple)")
    crawl_parser.add_argument("-y", "--year", type=int, help="Single year to crawl")
    crawl_parser.add_argument("--start-year", type=int, help="Start year filter")
    crawl_parser.add_argument("--end-year", type=int, help="End year filter")
    crawl_parser.add_argument("--date-from", type=str, help="Start judgment date filter in YYYY-MM-DD format")
    crawl_parser.add_argument("--date-to", type=str, help="End judgment date filter in YYYY-MM-DD format")
    crawl_parser.add_argument("-m", "--month", type=int, action="append", help="Month number (1-12, can specify multiple)")
    crawl_parser.add_argument("-q", "--query", type=str, help="Search query (e.g. 'doctypes:supremecourt section 302')")
    crawl_parser.add_argument("-n", "--limit", type=int, help="Max total documents to crawl")
    crawl_parser.add_argument("--max-pages", type=int, help="Max pages per search query")
    crawl_parser.add_argument("--workers", type=int, default=1, help="Number of concurrent worker crawlers for query jobs")
    crawl_parser.add_argument("-o", "--output-dir", default="./data", help="Output directory for data and PDFs")
    crawl_parser.add_argument("--no-pdf", action="store_true", help="Disable PDF downloads")
    crawl_parser.add_argument("--save-html", action="store_true", help="Save raw HTML files")
    crawl_parser.add_argument("--html-only", action="store_true", help="Save only raw HTML and skip PDF, text, markdown, and JSON outputs")
    crawl_parser.add_argument("--date-wise", action="store_true", help="Organize saved documents by parsed judgment date as year/month/day folders")
    crawl_parser.add_argument("--month-wise", action="store_true", help="Organize saved documents by parsed judgment date as year/month folders")
    crawl_parser.add_argument("--headless", action="store_true", default=True, help="Run in headless mode")
    crawl_parser.add_argument("--headed", action="store_false", dest="headless", help="Run in headed mode")
    crawl_parser.add_argument("--proxy", type=str, help="HTTP or SOCKS5 proxy URL")
    crawl_parser.add_argument("--proxy-source-url", type=str, help="Raw proxy list URL to fetch proxies from")
    crawl_parser.add_argument("--proxy-validate", action="store_true", help="Validate proxies fetched from the proxy source URL")
    crawl_parser.add_argument("--proxy-pool-size", type=int, default=5, help="How many validated proxies to keep from a source list")
    crawl_parser.add_argument("--geoip", action="store_true", help="Auto-detect locale and timezone from proxy")
    crawl_parser.add_argument("--human-preset", choices=["default", "careful"], default="default", help="CloakBrowser humanize behavioral preset")
    crawl_parser.add_argument("--timezone", type=str, help="Stealth IANA timezone (e.g. 'Asia/Kolkata')")
    crawl_parser.add_argument("--locale", type=str, help="Stealth BCP 47 locale (e.g. 'en-IN')")
    crawl_parser.add_argument("--no-humanize", action="store_true", help="Disable CloakBrowser humanize flag")
    crawl_parser.add_argument("--no-resume", action="store_true", help="Do not skip previously crawled documents")
    crawl_parser.add_argument("--license-key", type=str, help="CloakBrowser Pro license key")
    crawl_parser.add_argument("--delay-min", type=float, default=1.0, help="Min delay between requests in seconds")
    crawl_parser.add_argument("--delay-max", type=float, default=3.0, help="Max delay between requests in seconds")

    # Command: doc
    doc_parser = subparsers.add_parser("doc", help="Scrape a single document by doc ID")
    doc_parser.add_argument("doc_id", type=str, help="Indian Kanoon Document ID (e.g. 1878796)")
    doc_parser.add_argument("-o", "--output-dir", default="./data", help="Output directory")
    doc_parser.add_argument("--no-pdf", action="store_true", help="Disable PDF download")
    doc_parser.add_argument("--save-html", action="store_true", help="Save raw HTML")
    doc_parser.add_argument("--headless", action="store_true", default=True)

    # Command: brief
    brief_parser = subparsers.add_parser("brief", help="Generate a comprehensive, lawyer-ready legal Case Brief")
    brief_parser.add_argument("doc_id", type=str, help="Document ID to generate brief for")
    brief_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    # Command: topics
    topics_parser = subparsers.add_parser("topics", help="Classify a document into legal domains and topics")
    topics_parser.add_argument("doc_id", type=str, help="Document ID to classify")
    topics_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    # Command: citation-lookup
    cite_parser = subparsers.add_parser("citation-lookup", help="Search judgments by citation (e.g. 'SCC', 'AIR', 'SCR')")
    cite_parser.add_argument("citation", type=str, help="Citation string to search")
    cite_parser.add_argument("-n", "--limit", type=int, default=10, help="Max matches to display")
    cite_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    # Command: similar
    similar_parser = subparsers.add_parser("similar", help="Find conceptually similar judgments based on legal reasoning")
    similar_parser.add_argument("doc_id", type=str, help="Target document ID")
    similar_parser.add_argument("-n", "--limit", type=int, default=5, help="Max similar cases to return")
    similar_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    # Command: graph
    graph_parser = subparsers.add_parser("graph", help="Display the incoming and outgoing citation graph network")
    graph_parser.add_argument("doc_id", type=str, help="Source document ID")
    graph_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    # Command: search-local
    local_search_parser = subparsers.add_parser("search-local", help="Search downloaded judgments offline using SQLite FTS5")
    local_search_parser.add_argument("query", type=str, help="Search query or keyword")
    local_search_parser.add_argument("-n", "--limit", type=int, default=10, help="Max results to display")
    local_search_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory containing crawler.sqlite")
    local_search_parser.add_argument("--court", type=str, help="Filter results by court name or ID")
    local_search_parser.add_argument("--year", type=int, help="Filter results by judgment year")
    local_search_parser.add_argument("--date-from", type=str, help="Filter results from this date (YYYY-MM-DD)")
    local_search_parser.add_argument("--date-to", type=str, help="Filter results up to this date (YYYY-MM-DD)")

    # Command: stats
    stats_parser = subparsers.add_parser("stats", help="Show SQLite database and crawl statistics")
    stats_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory containing crawler.sqlite")

    # Command: export
    export_parser = subparsers.add_parser("export", help="Export scraped database records to JSONL or CSV")
    export_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")
    export_parser.add_argument("-f", "--output-file", default="./data/export.jsonl", help="Target JSONL/CSV file path")
    export_parser.add_argument("--format", choices=["jsonl", "csv"], default="jsonl", help="Export format")

    # Command: export-embeddings
    emb_parser = subparsers.add_parser("export-embeddings", help="Export chunked corpus for vector embeddings (OpenAI, HuggingFace, etc.)")
    emb_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")
    emb_parser.add_argument("-f", "--output-file", default="./data/embeddings_corpus.jsonl", help="Output JSONL path")
    emb_parser.add_argument("--chunk-size", type=int, default=1200, help="Max chunk character size")

    # Command: related-cases
    related_parser = subparsers.add_parser("related-cases", help="Show cases linked from a document via citation graph")
    related_parser.add_argument("doc_id", type=str, help="Source document ID")
    related_parser.add_argument("-n", "--limit", type=int, default=20, help="Max related cases to show")
    related_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    audit_parser = subparsers.add_parser("audit", help="Run an integrity audit over stored artifacts")
    audit_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    reset_parser = subparsers.add_parser("dev-reset", help="Delete crawl output and database for a clean development test run")
    reset_parser.add_argument("-o", "--output-dir", default="./data", help="Base output directory")

    proxy_parser = subparsers.add_parser("proxy-fetch", help="Fetch proxies from the IPLocate repo and optionally validate them")
    proxy_parser.add_argument("--proxy-source-url", default="https://raw.githubusercontent.com/iplocate/free-proxy-list/main/all-proxies.txt", help="Raw proxy list URL")
    proxy_parser.add_argument("-n", "--limit", type=int, default=10, help="Maximum proxies to display")
    proxy_parser.add_argument("--validate", action="store_true", help="Validate proxies before displaying them")
    proxy_parser.add_argument("--no-shuffle", action="store_true", help="Keep proxy order as received")

    # Command: cloak-info
    subparsers.add_parser("cloak-info", help="Show CloakBrowser stealth engine diagnostic status and binary information")

    args = parser.parse_args()
    setup_logging(args.verbose)

    if not args.command:
        parser.print_help()
        sys.exit(1)

    if args.command == "browse":
        handle_browse(args)
    elif args.command == "crawl":
        handle_crawl(args)
    elif args.command == "doc":
        handle_doc(args)
    elif args.command == "brief":
        handle_brief(args)
    elif args.command == "topics":
        handle_topics(args)
    elif args.command == "citation-lookup":
        handle_citation_lookup(args)
    elif args.command == "similar":
        handle_similar(args)
    elif args.command == "graph":
        handle_graph(args)
    elif args.command == "search-local":
        handle_search_local(args)
    elif args.command == "stats":
        handle_stats(args)
    elif args.command == "export":
        handle_export(args)
    elif args.command == "export-embeddings":
        handle_export_embeddings(args)
    elif args.command == "related-cases":
        handle_related_cases(args)
    elif args.command == "audit":
        handle_audit(args)
    elif args.command == "dev-reset":
        handle_dev_reset(args)
    elif args.command == "proxy-fetch":
        handle_proxy_fetch(args)
    elif args.command == "cloak-info":
        handle_cloak_info(args)


if __name__ == "__main__":
    main()
