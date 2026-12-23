//! Phase 3 verification tests: Shepardizing / precedent treatment rollup.

use indian_kanoon::shepard::{court_hierarchy_rank, estimate_bench_size, GoodLawSignal};
use indian_kanoon::{DocumentData, LegalResearchEngine, PrecedentItem, StorageConfig, StorageManager};
use tempfile::TempDir;

#[test]
fn test_court_rank_and_bench_estimation() {
    assert_eq!(court_hierarchy_rank(Some("Supreme Court of India")), 3);
    assert_eq!(court_hierarchy_rank(Some("Bombay High Court")), 2);
    assert_eq!(court_hierarchy_rank(Some("NCLT Mumbai")), 1);
    assert_eq!(court_hierarchy_rank(None), 0);

    assert_eq!(estimate_bench_size(Some("Constitution Bench")), 5);
    assert_eq!(estimate_bench_size(Some("Full Bench")), 3);
    assert_eq!(estimate_bench_size(Some("Division Bench")), 2);
    assert_eq!(
        estimate_bench_size(Some("H.J. Kania, Fazal Ali, and M. Patanjali Sastri")),
        3
    );
    assert_eq!(estimate_bench_size(Some("Justice R.F. Nariman")), 1);
}

#[test]
fn test_shepard_signal_progression_from_good_law_to_overruled() {
    let tmp = TempDir::new().unwrap();
    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().to_path_buf(),
        ..Default::default()
    })
    .unwrap();

    // Case A: 2-judge Supreme Court judgment
    let case_a = DocumentData {
        doc_id: "case_a".into(),
        url: "https://indiankanoon.org/doc/case_a/".into(),
        title: "Case A v. State".into(),
        court: Some("Supreme Court of India".into()),
        bench: Some("Justice A, Justice B".into()),
        judgment_date: Some("10 January, 1990".into()),
        judgment_date_iso: Some("1990-01-10".into()),
        clean_text: "Landmark decision A.".into(),
        ..Default::default()
    };
    storage.save_document(&case_a, None, None, None).unwrap();

    // Case B relies upon Case A -> GoodLaw
    let case_b = DocumentData {
        doc_id: "case_b".into(),
        url: "https://indiankanoon.org/doc/case_b/".into(),
        title: "Case B v. State".into(),
        court: Some("Bombay High Court".into()),
        bench: Some("Justice C".into()),
        judgment_date: Some("01 February, 2000".into()),
        judgment_date_iso: Some("2000-02-01".into()),
        clean_text: "Relied upon Case A.".into(),
        precedents_analyzed: vec![PrecedentItem {
            case_name: Some("Case A v. State".into()),
            doc_id: Some("case_a".into()),
            url: Some("/doc/case_a/".into()),
            treatment: Some("relied upon".into()),
            context: Some("Relied upon Case A squarely.".into()),
            citation: None,
        }],
        cited_doc_ids: vec!["case_a".into()],
        cited_urls: vec!["/doc/case_a/".into()],
        ..Default::default()
    };
    storage.save_document(&case_b, None, None, None).unwrap();

    let rep1 = storage.get_shepard_report("case_a").unwrap();
    assert_eq!(rep1.signal, GoodLawSignal::GoodLaw);
    assert_eq!(rep1.breakdown.relied_upon, 1);

    // Case C distinguishes Case A -> Distinguished
    let case_c = DocumentData {
        doc_id: "case_c".into(),
        url: "https://indiankanoon.org/doc/case_c/".into(),
        title: "Case C v. Union".into(),
        court: Some("Delhi High Court".into()),
        bench: Some("Justice D, Justice E".into()),
        judgment_date: Some("12 June, 2005".into()),
        judgment_date_iso: Some("2005-06-12".into()),
        clean_text: "Case A distinguished on facts.".into(),
        precedents_analyzed: vec![PrecedentItem {
            case_name: Some("Case A v. State".into()),
            doc_id: Some("case_a".into()),
            url: Some("/doc/case_a/".into()),
            treatment: Some("distinguished".into()),
            context: Some("Distinguished on factual matrix.".into()),
            citation: None,
        }],
        ..Default::default()
    };
    storage.save_document(&case_c, None, None, None).unwrap();

    let rep2 = storage.get_shepard_report("case_a").unwrap();
    assert_eq!(rep2.signal, GoodLawSignal::Distinguished);
    assert_eq!(rep2.breakdown.distinguished, 1);
    assert_eq!(rep2.breakdown.relied_upon, 1);

    // Case D (5-judge Constitution Bench of Supreme Court) overrules Case A -> Overruled + warning
    let case_d = DocumentData {
        doc_id: "case_d".into(),
        url: "https://indiankanoon.org/doc/case_d/".into(),
        title: "Case D v. Union".into(),
        court: Some("Supreme Court of India".into()),
        bench: Some("Constitution Bench".into()),
        judgment_date: Some("24 August, 2017".into()),
        judgment_date_iso: Some("2017-08-24".into()),
        clean_text: "Case A is expressly overruled.".into(),
        precedents_analyzed: vec![PrecedentItem {
            case_name: Some("Case A v. State".into()),
            doc_id: Some("case_a".into()),
            url: Some("/doc/case_a/".into()),
            treatment: Some("overruled".into()),
            context: Some("Expressly overruled as unconstitutional.".into()),
            citation: None,
        }],
        ..Default::default()
    };
    storage.save_document(&case_d, None, None, None).unwrap();

    let rep3 = storage.get_shepard_report("case_a").unwrap();
    assert_eq!(rep3.signal, GoodLawSignal::Overruled);
    assert_eq!(rep3.breakdown.overruled, 1);
    let warn = rep3.authoritative_warning.as_ref().unwrap();
    assert!(warn.contains("Case D v. Union"));
    assert!(warn.contains("larger/equal bench"));

    let brief = LegalResearchEngine::new().generate_case_brief_with_shepard(&case_a, Some(&rep3));
    assert_eq!(brief.good_law_signal.as_deref(), Some("🔴 OVERRULED"));
    assert!(brief.shepard_warning.is_some());
}
