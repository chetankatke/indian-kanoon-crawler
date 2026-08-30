# Constitution: Indian Kanoon Lawyer AI Research Platform

## Purpose
Build a resumable, scalable crawler for the full Indian Kanoon browse tree and turn the collected corpus into a lawyer-friendly AI research platform.

## Principles
1. Resume first
   - Every crawl must be restartable without duplicating work.
   - Interrupted runs should continue from persisted state.

2. Coverage over shortcuts
   - The crawler should traverse the full browse taxonomy.
   - Court, year, and month discovery should be exhaustive.

3. Speed with safety
   - Favor fast, concurrent crawling where the site and implementation allow it.
   - Preserve rate limiting, retry logic, and path safety.

4. HTML is the source of truth
   - Save raw HTML for long-term reprocessing.
   - Derived formats are optional and should never block acquisition.

5. Lawyer-first data model
   - Extract fields useful for legal research: parties, court, bench, citations, dates, topics, and references.
   - Keep outputs easy to search, compare, and cite.

6. AI-ready corpus
   - Make the dataset suitable for summarization, semantic search, citation graphs, and related-case discovery.
   - Preserve provenance for every extracted artifact.

7. Incremental extensibility
   - Add features in small layers that do not require rewriting the crawler.
   - Keep storage, parsing, analysis, and UI concerns separable.

8. Verifiable outputs
   - Every major feature should have a repeatable acceptance check.
   - Prefer deterministic file layouts and database records.
