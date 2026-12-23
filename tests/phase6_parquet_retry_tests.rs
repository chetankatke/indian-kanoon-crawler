//! Phase 6 verification tests: Apache Parquet exports (Snappy) and retry-failed queue logic.

use arrow_array::cast::AsArray;
use arrow_array::types::Float32Type;
use arrow_array::{Array, RecordBatchReader};
use indian_kanoon::parquet_export::{export_documents_parquet, export_embeddings_parquet};
use indian_kanoon::rag::LOCAL_EMBED_DIM;
use indian_kanoon::{
    compute_exponential_backoff, CrawlerConfig, DocumentData, IndianKanoonCrawler, RetryOptions,
    RetryTarget, StorageConfig, StorageManager,
};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::json;
use std::fs::File;
use tempfile::TempDir;

#[test]
fn test_parquet_documents_and_embeddings_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().to_path_buf(),
        ..Default::default()
    })
    .unwrap();

    for (id, title, text) in [
        (
            "pq1",
            "State v. One",
            "Trial under Section 302 IPC for murder and Article 21 liberty.",
        ),
        (
            "pq2",
            "State v. Two",
            "Bail sought under BNSS 482 and BNS 103(1).",
        ),
    ] {
        let doc = DocumentData {
            doc_id: id.into(),
            url: format!("https://indiankanoon.org/doc/{}/", id),
            title: title.into(),
            court: Some("Supreme Court of India".into()),
            judgment_date: Some("10 January, 2025".into()),
            judgment_date_iso: Some("2025-01-10".into()),
            acts: vec!["Constitution of India".into()],
            sections: vec!["21".into()],
            clean_text: text.into(),
            markdown_text: text.into(),
            ..Default::default()
        };
        storage.save_document(&doc, None, None, None).unwrap();
    }

    // Documents Parquet export + readback verification
    let docs_pq = tmp.path().join("exports").join("docs.parquet");
    let doc_count = export_documents_parquet(&storage, &docs_pq).unwrap();
    assert_eq!(doc_count, 2);
    let file = File::open(&docs_pq).unwrap();
    let reader = ParquetRecordBatchReaderBuilder::try_new(file)
        .unwrap()
        .build()
        .unwrap();
    let schema = reader.schema();
    assert!(schema.field_with_name("doc_id").is_ok());
    assert!(schema.field_with_name("good_law_signal").is_ok());
    assert!(schema.field_with_name("statutory_equivalents_json").is_ok());
    let mut read_rows = 0usize;
    for batch in reader {
        read_rows += batch.unwrap().num_rows();
    }
    assert_eq!(read_rows, 2);

    // Embeddings Parquet export + List<Float32> dim 384 verification
    let emb_pq = tmp.path().join("exports").join("embeddings.parquet");
    let chunk_count = export_embeddings_parquet(&storage, &emb_pq, 600).unwrap();
    assert!(chunk_count >= 4);
    let emb_file = File::open(&emb_pq).unwrap();
    let emb_reader = ParquetRecordBatchReaderBuilder::try_new(emb_file)
        .unwrap()
        .build()
        .unwrap();
    let mut emb_rows = 0usize;
    for batch in emb_reader {
        let b = batch.unwrap();
        emb_rows += b.num_rows();
        let list_col = b.column_by_name("embedding").unwrap().as_list::<i32>();
        for row_idx in 0..list_col.len() {
            let values = list_col.value(row_idx);
            let f32s = values.as_primitive::<Float32Type>();
            assert_eq!(f32s.len(), LOCAL_EMBED_DIM);
        }
    }
    assert_eq!(emb_rows, chunk_count);
}

#[test]
fn test_retry_failed_backoff_dry_run_and_reset_only() {
    assert!((compute_exponential_backoff(1.5, 0, 0.0) - 1.5).abs() < 1e-6);
    assert!((compute_exponential_backoff(1.5, 1, 0.0) - 3.0).abs() < 1e-6);
    assert!((compute_exponential_backoff(1.5, 2, 0.5) - 6.5).abs() < 1e-6);

    let tmp = TempDir::new().unwrap();
    let cfg = CrawlerConfig {
        storage: StorageConfig {
            output_dir: tmp.path().to_path_buf(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut crawler = IndianKanoonCrawler::new(cfg).unwrap();

    // Seed two failed doc items (one already exhausted at retries=3) and one failed manifest
    crawler
        .storage
        .enqueue_item("doc", "doc:101", &json!({ "doc_id": "101" }))
        .unwrap();
    crawler
        .storage
        .mark_queue_item("doc:101", "failed", Some("timeout"))
        .unwrap();

    crawler
        .storage
        .enqueue_item("doc", "doc:102", &json!({ "doc_id": "102" }))
        .unwrap();
    crawler
        .storage
        .mark_queue_item("doc:102", "failed", Some("timeout"))
        .unwrap();
    for _ in 0..3 {
        crawler
            .storage
            .record_queue_retry("doc:102", "failed", Some("still failing"))
            .unwrap();
    }

    crawler
        .storage
        .enqueue_manifest(
            "browse:supremecourt:2024:test",
            "browse_query",
            &json!({ "query": "doctypes:supremecourt", "court_folder": "supremecourt", "year_folder": "2024", "last_page": 0 }),
        )
        .unwrap();
    crawler
        .storage
        .mark_manifest("browse:supremecourt:2024:test", "failed", 0, Some("503"))
        .unwrap();

    // Dry run: only doc:101 (retries=0 < 3) and 1 manifest are eligible; state unchanged
    let dry = crawler
        .retry_failed(&RetryOptions {
            target: RetryTarget::All,
            max_retries: 3,
            backoff_base_secs: 1.5,
            limit: 50,
            reset_only: false,
            dry_run: true,
        })
        .unwrap();
    assert_eq!(dry.eligible_docs, 1);
    assert_eq!(dry.eligible_manifests, 1);
    assert_eq!(dry.reset_docs, 0);

    // Reset-only: transitions eligible failed items back to pending without starting Chrome
    let reset = crawler
        .retry_failed(&RetryOptions {
            target: RetryTarget::All,
            max_retries: 3,
            backoff_base_secs: 1.5,
            limit: 50,
            reset_only: true,
            dry_run: false,
        })
        .unwrap();
    assert_eq!(reset.reset_docs, 1);
    assert_eq!(reset.reset_manifests, 1);

    let stats = crawler.storage.get_stats().unwrap();
    assert_eq!(stats.queue.get("pending").copied().unwrap_or(0), 1);
    assert_eq!(stats.queue.get("failed").copied().unwrap_or(0), 1); // doc:102 remains failed
    assert_eq!(stats.manifests.get("pending").copied().unwrap_or(0), 1);
}
