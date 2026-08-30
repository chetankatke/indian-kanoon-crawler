# Feature Specification: Month-Wise HTML-Only Crawling

## Problem
The crawler can already fetch Indian Kanoon judgments, but the default output includes PDFs and extra derived formats that slow large runs down. For high-volume court crawls, the user wants:

- HTML-only storage
- month-wise folder organization
- a workflow focused on 2026 judgments

## Goals
- Save only the raw HTML for each judgment.
- Organize files under `court/year/month/doc_id/`.
- Support 2026 crawl runs cleanly through CLI flags.
- Preserve SQLite indexing and resume behavior.

## Non-Goals
- Do not redesign the crawler architecture.
- Do not add new extraction pipelines.
- Do not change the underlying browser or scraping strategy.

## User Stories
- As a user, I can crawl Bombay High Court judgments for 2026 and save only HTML.
- As a user, I can find saved documents in month folders instead of day folders.
- As a user, I can resume a crawl without duplicating already-saved docs.

## Requirements
### Functional
- The CLI must expose an option to save only HTML.
- The CLI must expose an option to organize output by judgment month.
- When month-wise mode is enabled, saved files must use the parsed judgment date month if available.
- If the judgment date cannot be parsed, fall back to the existing year-based layout.
- SQLite metadata must still be written.

### Quality
- Folder names must be sanitized.
- Output paths must remain safely inside the configured output directory.
- The feature must be compatible with existing crawl commands.

## Acceptance Criteria
- Running a 2026 Bombay crawl with month-wise + HTML-only creates files beneath `data/bombay/2026/<month>/...`.
- No PDF, text, markdown, or JSON files are written in HTML-only mode.
- Existing crawl stats and resume behavior continue to work.
