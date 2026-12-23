//! Indian Kanoon Web Crawler & Offline Legal AI Research Platform (Rust).

pub mod ai_research;
pub mod browser;
pub mod cli;
pub mod config;
pub mod crawler;
pub mod doc_parser;
pub mod hierarchy;
pub mod llm;
pub mod parquet_export;
pub mod proxy_utils;
pub mod rag;
pub mod search;
pub mod server;
pub mod shepard;
pub mod statute_mapper;
pub mod storage;
pub mod utils;

pub use ai_research::{CaseBrief, CorpusChunk, LegalResearchEngine, LegalTopicMatch, SimilarityMatch};
pub use browser::{BrowserError, BrowserManager};
pub use config::{BrowserConfig, CrawlerConfig, StorageConfig};
pub use crawler::{compute_exponential_backoff, IndianKanoonCrawler, RetryOptions, RetryReport, RetryTarget};
pub use doc_parser::{ArgumentItem, DocumentData, DocumentParser, PrecedentItem};
pub use hierarchy::{CourtInfo, HierarchyExplorer, MonthInfo, YearInfo};
pub use llm::{GroundedHolding, GroundedSynthesis, LlmClientConfig, LlmProvider, LlmSynthesizer};
pub use parquet_export::{export_documents_parquet, export_embeddings_parquet};
pub use rag::{
    EmbeddingProvider, HttpEmbedder, HybridRagEngine, LocalLegalEmbedder, RagHit, RagQueryOptions,
    RagSearchMode,
};
pub use search::{SearchResultItem, SearchScraper};
pub use shepard::{CitingAuthority, GoodLawSignal, ShepardReport, TreatmentBreakdown};
pub use statute_mapper::{ExpandedSearchQuery, MatchedStatute, StatuteCode, StatuteMapping};
pub use storage::{CitationGraph, LocalSearchHit, QueueRow, ReparseReport, SavedPaths, StorageManager, StorageStats};
