//! Phase 4 verification tests: Hybrid Dense + BM25 RAG with RRF and Axum 0.8 REST API.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use indian_kanoon::rag::{
    cosine_similarity, decode_f32_vec, encode_f32_vec, EmbeddingProvider, HybridRagEngine,
    LocalLegalEmbedder, RagQueryOptions, RagSearchMode, LOCAL_EMBED_DIM,
};
use indian_kanoon::server::build_router;
use indian_kanoon::{DocumentData, StorageConfig, StorageManager};
use tempfile::TempDir;
use tower::ServiceExt;

fn seed_corpus(tmp: &TempDir) -> StorageManager {
    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().to_path_buf(),
        ..Default::default()
    })
    .unwrap();

    let d1 = DocumentData {
        doc_id: "rag1".into(),
        url: "https://indiankanoon.org/doc/rag1/".into(),
        title: "State v. Murder Appeal (2025)".into(),
        court: Some("Supreme Court of India".into()),
        judgment_date: Some("10 January, 2025".into()),
        judgment_date_iso: Some("2025-01-10".into()),
        clean_text: "Offence prosecuted under BNS 103(1) for culpable homicide amounting to murder and life imprisonment.".into(),
        ..Default::default()
    };
    let d2 = DocumentData {
        doc_id: "rag2".into(),
        url: "https://indiankanoon.org/doc/rag2/".into(),
        title: "Acme Shipping v. Port Authority (2020)".into(),
        court: Some("Bombay High Court".into()),
        judgment_date: Some("05 March, 2020".into()),
        judgment_date_iso: Some("2020-03-05".into()),
        clean_text: "Admiralty arrest of vessel for unpaid bunker supplies, maritime lien, and salvage claims.".into(),
        ..Default::default()
    };
    storage.save_document(&d1, None, None, None).unwrap();
    storage.save_document(&d2, None, None, None).unwrap();
    storage
}

#[test]
fn test_local_embedder_statute_alignment_and_roundtrip() {
    let emb = LocalLegalEmbedder::new();
    let v1 = emb.embed("Section 302 IPC murder").unwrap();
    let v2 = emb.embed("BNS 103 murder").unwrap();
    let v3 = emb.embed("Maritime salvage lien on cargo vessel").unwrap();

    assert_eq!(v1.len(), LOCAL_EMBED_DIM);
    let roundtrip = decode_f32_vec(&encode_f32_vec(&v1));
    assert_eq!(roundtrip.len(), LOCAL_EMBED_DIM);
    assert!((cosine_similarity(&v1, &roundtrip) - 1.0).abs() < 1e-5);

    let sim_cross_era = cosine_similarity(&v1, &v2);
    let sim_unrelated = cosine_similarity(&v1, &v3);
    assert!(sim_cross_era > sim_unrelated);
    assert!(sim_cross_era > 0.3);
}

#[test]
fn test_hybrid_rag_indexing_and_rrf_search() {
    let tmp = TempDir::new().unwrap();
    let storage = seed_corpus(&tmp);
    let engine = HybridRagEngine::default();

    let count = engine.index_all(&storage, 600, false).unwrap();
    assert!(count >= 4);

    // Query using legacy IPC 302 with typo-adjacent phrasing hits 2025 BNS 103 judgment via RRF
    let hits = engine
        .search(
            &storage,
            "Section 302 IPC homicide",
            RagSearchMode::Hybrid,
            &RagQueryOptions::default(),
        )
        .unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].doc_id, "rag1");
    assert!(hits[0].rrf_score > 0.0);

    // Dense-only retrieval also surfaces admiralty case for vessel supply query
    let dense_hits = engine
        .search(
            &storage,
            "ship arrest maritime bunker claim",
            RagSearchMode::Dense,
            &RagQueryOptions::default(),
        )
        .unwrap();
    assert!(!dense_hits.is_empty());
    assert_eq!(dense_hits[0].doc_id, "rag2");
}

#[tokio::test]
async fn test_axum_explorer_routes() {
    let tmp = TempDir::new().unwrap();
    let _storage = seed_corpus(&tmp);
    let app = build_router(tmp.path().to_path_buf());

    for (path, expected_substr) in [
        ("/", "Indian Kanoon Legal AI Explorer"),
        ("/api/stats", "\"total_documents\":2"),
        ("/api/search?q=Section%20302%20IPC&mode=hybrid", "rag1"),
        ("/api/docs/rag1", "State v. Murder Appeal"),
        ("/api/docs/rag1/brief", "executive_summary"),
        ("/api/docs/rag1/graph", "total_cites"),
        ("/api/docs/rag1/shepard", "good_law"),
        ("/api/statutes/map?q=Section%20482%20CrPC", "528"),
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "failed route {}", path);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&body);
        if path == "/api/docs/rag1/shepard" {
            assert!(text.contains("signal"), "body={}", text);
        } else {
            assert!(
                text.contains(expected_substr),
                "route {} missing '{}': {}",
                path,
                expected_substr,
                text
            );
        }
    }

    let not_found = app
        .oneshot(
            Request::builder()
                .uri("/api/docs/missing_doc")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_found.status(), StatusCode::NOT_FOUND);
}
