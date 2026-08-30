# Implementation Plan: Month-Wise HTML-Only Crawling

## Approach
We will keep the crawler pipeline intact and scope the change to configuration, storage path resolution, and CLI flags. This gives the user the speed win they want without disturbing crawl logic or database compatibility.

## Implementation Steps
1. Add storage configuration flags for month-wise and HTML-only output modes.
2. Update document path resolution to use parsed judgment dates and month folders when enabled.
3. Update the CLI to expose the new options and display the chosen mode.
4. Verify the code compiles and the CLI help reflects the new flags.

## Risks
- Some Indian Kanoon pages may not expose a parseable judgment date.
- Some docs will fall back to the year-based path if date parsing fails.
- HTML-only mode intentionally reduces the generated artifacts; users must rely on HTML plus SQLite metadata.
