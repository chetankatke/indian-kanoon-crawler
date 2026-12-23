//! Phase 5 verification tests: LLM grounded synthesis ([Para N] verification) and offline reparse.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use http_body_util::BodyExt;
use indian_kanoon::llm::{
    number_paragraphs, validate_and_clean_synthesis, GroundedHolding, GroundedSynthesis,
    LlmClientConfig, LlmProvider, LlmSynthesizer,
};
use indian_kanoon::server::build_router;
use indian_kanoon::{DocumentData, StorageConfig, StorageManager};
use serde_json::json;
use tempfile::TempDir;
use tower::ServiceExt;

#[test]
fn test_paragraph_numbering_and_invalid_ref_stripping() {
    let text = "First paragraph facts.\n\nSecond paragraph issue.\n\n\nThird paragraph holding.";
    let (numbered, paras) = number_paragraphs(text);
    assert_eq!(paras.len(), 3);
    assert!(numbered.contains("[Para 1] First paragraph facts."));
    assert!(numbered.contains("[Para 3] Third paragraph holding."));

    let raw = GroundedSynthesis {
        doc_id: "d1".into(),
        provider: "ollama".into(),
        model: "llama3.1".into(),
        headnote: "Headnote.".into(),
        material_facts: "Facts.".into(),
        issues: vec!["Issue 1".into()],
        holdings: vec![GroundedHolding {
            proposition: "Holding A".into(),
            paragraph_refs: vec![0, 3, 2, 2, 99],
        }],
        ratio_decidendi: "Ratio.".into(),
        disposition: "Dismissed".into(),
        total_paragraphs: 0,
        stripped_invalid_refs: 0,
    };

    let cleaned = validate_and_clean_synthesis(raw, paras.len());
    assert_eq!(cleaned.total_paragraphs, 3);
    assert_eq!(cleaned.holdings[0].paragraph_refs, vec![2, 3]);
    assert_eq!(cleaned.stripped_invalid_refs, 2);
}

#[tokio::test]
async fn test_llm_synthesizer_mock_server_and_brief_api() {
    // Mock OpenAI-compatible chat completions endpoint returning JSON wrapped in code fences
    // with one hallucinated paragraph ref (99) and two valid refs (1, 2).
    let mock_app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let content = r#"```json
{
  "headnote": "Preventive detention must conform to procedure established by law.",
  "material_facts": "Detenu challenged detention order under Article 21.",
  "issues": ["Whether Section 14 violates Article 21?"],
  "holdings": [{"proposition": "Section 14 is unconstitutional.", "paragraph_refs": [1, 2, 99]}],
  "ratio_decidendi": "Personal liberty cannot be curtailed arbitrarily.",
  "disposition": "Petition Partly Allowed"
}
```"#;
            Json(json!({
                "choices": [{
                    "message": { "content": content }
                }]
            }))
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = TempDir::new().unwrap();
    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().to_path_buf(),
        ..Default::default()
    })
    .unwrap();

    let doc = DocumentData {
        doc_id: "syn1".into(),
        url: "https://indiankanoon.org/doc/syn1/".into(),
        title: "Gopalan v. State of Madras".into(),
        court: Some("Supreme Court of India".into()),
        clean_text: "Detenu challenged detention under Article 21.\n\nSection 14 prevents disclosure of grounds.".into(),
        ..Default::default()
    };
    storage.save_document(&doc, None, None, None).unwrap();

    let cfg = LlmClientConfig::for_provider(
        LlmProvider::OpenAi,
        Some("mock-model".into()),
        Some(format!("http://{}", addr)),
        Some("test-key".into()),
    );
    let syn = LlmSynthesizer::new(cfg).unwrap().synthesize(&doc).await.unwrap();
    assert_eq!(syn.total_paragraphs, 2);
    assert_eq!(syn.stripped_invalid_refs, 1);
    assert_eq!(syn.holdings[0].paragraph_refs, vec![1, 2]);
    assert!(syn.headnote.contains("procedure established by law"));

    storage.save_synthesis(&syn).unwrap();
    let loaded = storage.get_synthesis("syn1").unwrap().unwrap();
    assert_eq!(loaded.headnote, syn.headnote);

    // Verify Axum /api/docs/{doc_id}/brief includes grounded_synthesis
    let app = build_router(tmp.path().to_path_buf());
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/docs/syn1/brief")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("grounded_synthesis"), "body={}", text);
    assert!(text.contains("Section 14 is unconstitutional"), "body={}", text);

    server_handle.abort();
}

#[test]
fn test_reparse_corpus_offline_text_and_html() {
    let tmp = TempDir::new().unwrap();
    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().to_path_buf(),
        ..Default::default()
    })
    .unwrap();

    // Text-only minimal document (simulating older scrape before parser upgrades)
    let text_doc = DocumentData {
        doc_id: "900001".into(),
        url: "https://indiankanoon.org/doc/900001/".into(),
        title: "State vs Kumar on 14 May, 2024".into(),
        court: Some("Supreme Court of India".into()),
        clean_text: "Accused charged under Section 302 of the Indian Penal Code.\n\nWhether the conviction under Section 302 IPC is sustainable?\n\nORDER: The appeal dismissed with costs.".into(),
        ..Default::default()
    };
    storage.save_document(&text_doc, None, None, None).unwrap();

    // HTML-backed document with raw Indian Kanoon markup saved alongside .json
    let html_doc = DocumentData {
        doc_id: "900002".into(),
        url: "https://indiankanoon.org/doc/900002/".into(),
        title: "Placeholder Title".into(),
        clean_text: "old text".into(),
        ..Default::default()
    };
    storage.save_document(&html_doc, None, None, None).unwrap();
    let html_dir = storage
        .get_doc_dir("900002", None, None, None)
        .unwrap();
    std::fs::write(
        html_dir.join("900002.html"),
        r#"<html><body>
            <h2 class="doc_title">Alpha vs Beta on 01 June, 2025</h2>
            <h3 class="docsource_main">Delhi High Court</h3>
            <div class="judgments">
              <p>Relying on <a href="/doc/900001/">State vs Kumar</a>, the petition allowed under BNS 103.</p>
            </div>
        </body></html>"#,
    )
    .unwrap();

    let report = storage.reparse_corpus(None, true).unwrap();
    assert_eq!(report.total_checked, 2);
    assert_eq!(report.reparsed_from_html, 1);
    assert_eq!(report.reparsed_from_text, 1);
    assert!(report.rag_chunks_indexed >= 2);

    let updated_txt = storage.get_document_data("900001").unwrap().unwrap();
    assert!(updated_txt.acts.iter().any(|a| a == "Indian Penal Code"));
    assert!(updated_txt.sections.iter().any(|s| s == "302"));
    assert_eq!(updated_txt.outcome.as_deref(), Some("Appeal Dismissed"));
    assert!(!updated_txt.issues.is_empty());

    let updated_html = storage.get_document_data("900002").unwrap().unwrap();
    assert_eq!(updated_html.title, "Alpha vs Beta on 01 June, 2025");
    assert_eq!(updated_html.court.as_deref(), Some("Delhi High Court"));
    assert_eq!(updated_html.outcome.as_deref(), Some("Petition Allowed"));

    // Verify Shepard citation link from 900002 -> 900001 was refreshed during reparse
    let shep = storage.get_shepard_report("900001").unwrap();
    assert_eq!(shep.breakdown.relied_upon, 1);
}
