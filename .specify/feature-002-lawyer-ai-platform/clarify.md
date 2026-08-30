# Clarifications: Full Indian Kanoon Lawyer AI Research Platform

## Decisions
- The archived source format is raw HTML.
- PDF, text, markdown, and JSON are optional derived artifacts.
- Resume behavior is mandatory, not optional.
- Concurrency is allowed for crawl jobs, but each worker must remain isolated enough to avoid shared-browser corruption.
- The initial AI feature set should prioritize retrieval and study aids over model-specific chat UX.

## Open Questions
- Should the first-pass AI layer use embeddings, summaries, or both?
- Should semantic search use a local vector store or stay database-backed initially?
- Should exports prioritize JSONL or parquet for the first release?
- Should browse crawl coverage be organized primarily by court/date or by browse hierarchy?

## Assumptions
- The corpus will grow large enough that month-wise and court-wise foldering are necessary.
- Users care more about stable restarts and offline research than about flashy UI.
- The project should remain usable without an OpenAI API key.
