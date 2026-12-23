//! Phase 2 verification tests: IPC/CrPC/IEA <-> BNS/BNSS/BSA statutory cross-mapper.

use indian_kanoon::statute_mapper::{
    all_mappings, expand_search_query, lookup, map_document_provisions, parse_and_lookup,
    StatuteCode,
};
use indian_kanoon::{DocumentData, LegalResearchEngine, StorageConfig, StorageManager};
use tempfile::TempDir;

#[test]
fn test_bidirectional_statute_lookup() {
    assert!(all_mappings().len() >= 150);

    // IPC <-> BNS
    let ipc302 = lookup(StatuteCode::Ipc, "302");
    assert_eq!(ipc302.len(), 1);
    assert_eq!(ipc302[0].new_code, StatuteCode::Bns);
    assert_eq!(ipc302[0].new_section, "103(1)");

    let bns103 = lookup(StatuteCode::Bns, "103");
    assert_eq!(bns103.len(), 1);
    assert_eq!(bns103[0].old_code, StatuteCode::Ipc);
    assert_eq!(bns103[0].old_section, "302");

    // CrPC <-> BNSS
    let crpc482 = lookup(StatuteCode::Crpc, "482");
    assert_eq!(crpc482[0].new_section, "528");
    let bnss528 = lookup(StatuteCode::Bnss, "528");
    assert_eq!(bnss528[0].old_section, "482");

    // IEA <-> BSA
    let iea65b = lookup(StatuteCode::Iea, "65B");
    assert_eq!(iea65b[0].new_section, "63");
    let bsa63 = lookup(StatuteCode::Bsa, "63");
    assert_eq!(bsa63[0].old_section, "65B");
}

#[test]
fn test_free_text_parsing_and_brief_enrichment() {
    let matches = parse_and_lookup(
        "Quashing sought u/s 482 CrPC for offences under Section 302 IPC and Section 65B of the Indian Evidence Act.",
    );
    let ids: Vec<&str> = matches.iter().map(|m| m.canonical_id.as_str()).collect();
    assert!(ids.iter().any(|id| id.contains("crpc_482_bnss_528")));
    assert!(ids.iter().any(|id| id.contains("ipc_302_bns_103")));
    assert!(ids.iter().any(|id| id.contains("iea_65b_bsa_63")));

    let eqs = map_document_provisions(
        &["Indian Penal Code".into()],
        &["420".into()],
        "Accused charged under Section 420 IPC.",
    );
    assert!(eqs.iter().any(|e| e.contains("BNS Section 318(4)")));

    let doc = DocumentData {
        doc_id: "501".into(),
        url: "https://indiankanoon.org/doc/501/".into(),
        title: "State v. Ravi".into(),
        clean_text: "Bail petition under BNSS 482 and BNS 318(4).".into(),
        ..Default::default()
    };
    let brief = LegalResearchEngine::new().generate_case_brief(&doc);
    assert!(brief.statutory_equivalents.iter().any(|s| s.contains("CrPC Section 438")));
    assert!(brief.statutory_equivalents.iter().any(|s| s.contains("IPC Section 420")));
}

#[test]
fn test_fts5_cross_era_search_expansion() {
    let tmp = TempDir::new().unwrap();
    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().to_path_buf(),
        ..Default::default()
    })
    .unwrap();

    let old_doc = DocumentData {
        doc_id: "old1".into(),
        url: "https://indiankanoon.org/doc/old1/".into(),
        title: "State v. Old Case (2018)".into(),
        court: Some("Supreme Court of India".into()),
        judgment_date: Some("10 January, 2018".into()),
        judgment_date_iso: Some("2018-01-10".into()),
        clean_text: "Conviction confirmed under Section 302 IPC for murder.".into(),
        ..Default::default()
    };
    let new_doc = DocumentData {
        doc_id: "new1".into(),
        url: "https://indiankanoon.org/doc/new1/".into(),
        title: "State v. New Case (2025)".into(),
        court: Some("Supreme Court of India".into()),
        judgment_date: Some("15 February, 2025".into()),
        judgment_date_iso: Some("2025-02-15".into()),
        clean_text: "Charge framed under BNS 103 for murder trial.".into(),
        ..Default::default()
    };
    storage.save_document(&old_doc, None, None, None).unwrap();
    storage.save_document(&new_doc, None, None, None).unwrap();

    let expanded = expand_search_query("Section 302 IPC");
    assert!(!expanded.applied_mappings.is_empty());

    // Searching legacy IPC 302 with expansion retrieves both 2018 IPC and 2025 BNS judgments
    let hits = storage
        .search_local_docs("Section 302 IPC", 10, None, None, None, None, true)
        .unwrap();
    let ids: Vec<&str> = hits.iter().map(|h| h.doc_id.as_str()).collect();
    assert!(ids.contains(&"old1"));
    assert!(ids.contains(&"new1"));

    // Searching BNS 103 also retrieves both
    let rev_hits = storage
        .search_local_docs("BNS 103", 10, None, None, None, None, true)
        .unwrap();
    let rev_ids: Vec<&str> = rev_hits.iter().map(|h| h.doc_id.as_str()).collect();
    assert!(rev_ids.contains(&"old1"));
    assert!(rev_ids.contains(&"new1"));
}
