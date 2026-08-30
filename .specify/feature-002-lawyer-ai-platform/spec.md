# Feature Specification: Full Indian Kanoon Lawyer AI Research Platform

## Summary
Create a resumable crawler and analysis platform that can crawl the full Indian Kanoon browse tree asynchronously or concurrently, persist the corpus in a stable layout, and provide AI-assisted legal research capabilities for lawyers.

## Problem Statement
The current project can crawl parts of Indian Kanoon, but large-scale research needs more than raw scraping:
- full browse coverage
- reliable resume after interruption
- faster crawling at scale
- HTML-first archiving
- legal-research-ready extraction
- AI features that help lawyers study judgments efficiently

## Goals
- Crawl the full `/browse/` taxonomy.
- Support resumable large crawls with deduplication.
- Support concurrent crawl execution where safe.
- Save raw HTML as the canonical archived artifact.
- Organize output by court and date granularity.
- Build research features for lawyers on top of the corpus.

## Non-Goals
- Do not rewrite the crawler from scratch.
- Do not depend on a single external AI provider.
- Do not require a live browser session for all downstream analysis.

## Personas
- Lawyer: wants fast retrieval, summaries, citations, and related cases.
- Researcher: wants offline corpus search and exports.
- Operator: wants stable crawl jobs, retries, and resume support.

## Core User Stories
- As a lawyer, I can search judgments semantically and by citation.
- As a lawyer, I can jump from a case to related cases and cited authorities.
- As an operator, I can stop and resume a crawl without losing progress.
- As a researcher, I can export a clean corpus for downstream AI workflows.
- As a user, I can crawl the full browse tree over time with minimal manual intervention.

## Functional Requirements
### Crawl orchestration
- Traverse all browse categories, courts, years, and months.
- Support crawl by browse tree and by explicit query.
- Support resuming based on persisted crawl state.
- Deduplicate by document ID and document URL.
- Allow configurable concurrency for crawl jobs.
- Respect configurable delays, retries, and rate-limit backoff.

### Storage and layout
- Save raw HTML for every judgment by default in archival mode.
- Allow optional derived outputs: text, markdown, JSON, PDF.
- Organize storage by court and date hierarchy.
- Preserve a stable path schema for later replay and reprocessing.

### Metadata extraction
- Extract title, court/source, bench, citations, judgment date, citation counts, and raw HTML.
- Parse and normalize date values where possible.
- Extract legal references such as sections, acts, and linked cases when detectable.
- Capture enough provenance to explain how a field was derived.

### Search and retrieval
- Provide local full-text search over saved judgments.
- Support semantic search over the corpus.
- Support citation-based lookup and related-case discovery.
- Support filtered search by court, year, month, and date range.

### AI research features
- Judgment summarization.
- Query answering over the corpus.
- Case similarity and related-case ranking.
- Citation graph generation.
- Judge, court, and topic clustering.
- Highlighting of key passages and matched snippets.
- Optional embeddings indexing for semantic retrieval.

### Operator features
- Crawl progress reporting.
- Queue and resume status inspection.
- Export jobs for JSONL, CSV, or parquet-like corpora.
- Integrity checks for missing or corrupt artifacts.
- Audit trail of crawl runs and failures.

## Quality Requirements
- Path traversal must be prevented.
- Browser credentials and proxies must be masked in logs.
- Resume logic must not overwrite useful existing artifacts.
- Concurrency must not corrupt the database or output layout.
- Derived AI features must preserve source links and document IDs.

## Acceptance Criteria
- A full-browse crawl can run in resumable batches.
- Previously crawled docs are skipped on restart.
- HTML-only archive mode works for large corpus runs.
- Month-wise or day-wise layouts can be selected.
- Local search and AI study features can operate on stored data.
- The system can support ongoing incremental crawl updates.
