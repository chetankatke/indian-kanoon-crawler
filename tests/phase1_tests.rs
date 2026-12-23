//! Phase 1 verification tests for the Rust port of indian-kanoon-crawler.

use indian_kanoon::browser::BrowserManager;
use indian_kanoon::utils::{
    extract_date_parts, normalize_judgment_date_iso, parse_judgment_date, sanitize_path_segment,
};
use indian_kanoon::{
    CrawlerConfig, DocumentParser, HierarchyExplorer, LegalResearchEngine, SearchScraper,
    StorageConfig, StorageManager,
};
use std::fs;
use tempfile::TempDir;

const SAMPLE_JUDGMENT_HTML: &str = r#"
<!DOCTYPE html>
<html>
<head><title>A.K. Gopalan vs The State Of Madras on 19 May, 1950</title></head>
<body>
  <h2 class="doc_title">A.K. Gopalan vs The State Of Madras on 19 May, 1950 (Petition No. 13 of 1950)</h2>
  <h3 class="docsource_main">Supreme Court of India</h3>
  <h3 class="doc_bench">Bench: H.J. Kania, Fazal Ali, M. Patanjali Sastri</h3>
  <h3 class="doc_citations">Equivalent citations: 1950 AIR 27, 1950 SCR 88</h3>
  <div class="covers">Cites 12 - Cited by 450</div>
  <div class="judgments">
    <p>Mr. M.K. Nambiar, Senior Advocate for Petitioner; Mr. K. Rajah Aiyar, Advocate General for Respondent.</p>
    <p>Mr. M.K. Nambiar submitted that preventive detention under the Preventive Detention Act violates Article 21 and Article 19 of the Constitution of India.</p>
    <p>The following questions arise for consideration: (1) Whether preventive detention contravenes Article 21 of the Constitution of India? (2) Whether Section 14 of the Preventive Detention Act is ultra vires?</p>
    <p>Relying on <a href="/doc/999001/">Rex v. Halliday</a>, we hold that Article 21 protects against deprivation of personal liberty except according to procedure established by law.</p>
    <p>The decision in <a href="/doc/999002/">Liversidge v. Anderson</a> (1942) AIR SC 10 was distinguished on the statutory wording, while reference was also made to Bharatiya Nyaya Sanhita and Order VII Rule 11 of the Code of Civil Procedure.</p>
    <p>ORDER: Section 14 is declared ultra vires, and the petition dismissed in part.</p>
  </div>
</body>
</html>
"#;

#[test]
fn test_date_and_path_utilities() {
    assert_eq!(
        parse_judgment_date(Some("24 January, 1950")).unwrap().to_string(),
        "1950-01-24"
    );
    assert_eq!(
        parse_judgment_date(Some("14th May 2020")).unwrap().to_string(),
        "2020-05-14"
    );
    assert_eq!(
        normalize_judgment_date_iso(Some("15.08.2021")).as_deref(),
        Some("2021-08-15")
    );
    assert_eq!(
        extract_date_parts(Some("19 May, 1950")),
        Some(("1950".into(), "05".into(), "19".into()))
    );
    assert_eq!(sanitize_path_segment(Some("../../etc/passwd"), "x"), "etc_passwd");
    assert_eq!(
        sanitize_path_segment(Some("Supreme Court of India"), "x"),
        "supreme_court_of_india"
    );
}

#[test]
fn test_config_validation() {
    let ok = CrawlerConfig {
        start_year: Some(1950),
        end_year: Some(1955),
        months: vec![1, 12],
        date_from: Some("1950-01-01".into()),
        date_to: Some("1950-12-31".into()),
        ..Default::default()
    };
    assert!(ok.validate().is_ok());

    assert!(CrawlerConfig {
        start_year: Some(2022),
        end_year: Some(2020),
        ..Default::default()
    }
    .validate()
    .is_err());

    assert!(CrawlerConfig {
        delay_min: 5.0,
        delay_max: 2.0,
        ..Default::default()
    }
    .validate()
    .is_err());

    assert!(CrawlerConfig {
        months: vec![0, 13],
        ..Default::default()
    }
    .validate()
    .is_err());

    assert!(CrawlerConfig {
        date_from: Some("2024-05-10".into()),
        date_to: Some("2024-01-01".into()),
        ..Default::default()
    }
    .validate()
    .is_err());

    assert!(CrawlerConfig {
        date_from: Some("10-05-2024".into()),
        ..Default::default()
    }
    .validate()
    .is_err());
}

#[test]
fn test_challenge_detection_fail_fast() {
    assert!(BrowserManager::is_challenge_html("<html><title>Just a moment...</title></html>"));
    assert!(BrowserManager::is_challenge_html("<div class=\"cf-chl-widget\"></div>"));
    assert!(BrowserManager::is_challenge_html("<script src=\"turnstile\"></script>"));
    assert!(BrowserManager::is_challenge_html("<div class=\"g-recaptcha\"></div>"));
    assert!(!BrowserManager::is_challenge_html(SAMPLE_JUDGMENT_HTML));
}

#[test]
fn test_hierarchy_and_search_html_parsing_no_double_encoding() {
    let explorer = HierarchyExplorer::default();
    let courts_html = r#"
    <table class="browsecat">
      <tr class="cathead"><td>Apex Courts</td></tr>
      <tr><td><a href="/browse/supremecourt/">Supreme Court of India</a></td></tr>
    </table>
    "#;
    let courts = explorer.parse_courts_html(courts_html);
    assert_eq!(courts.len(), 1);
    assert_eq!(courts[0].court_id, "supremecourt");
    assert_eq!(courts[0].category, "Apex Courts");

    let years_html = r#"<div class="browselist"><a href="/browse/supremecourt/1950/">1950</a> (61)</div>"#;
    let years = explorer.parse_court_years_html("supremecourt", years_html);
    assert_eq!(years.len(), 1);
    assert_eq!(years[0].year, 1950);
    assert_eq!(years[0].doc_count, 61);

    let months_html = r#"<div class="browselist"><a href="/search/?formInput=doctypes%3A+supremecourt+fromdate%3A+1-5-1950+todate%3A+31-5-1950">May</a></div>"#;
    let months = explorer.parse_year_months_html("supremecourt", 1950, months_html);
    assert_eq!(months.len(), 1);
    assert_eq!(
        months[0].search_query,
        "doctypes: supremecourt fromdate: 1-5-1950 todate: 31-5-1950"
    );

    let scraper = SearchScraper::default();
    let built_url = scraper.build_search_url(&months[0].search_query, 1);
    assert!(!built_url.contains("%253A"));
    assert!(built_url.contains("pagenum=1"));

    let search_html = r#"
    <article class="result">
      <h4 class="result_title"><a href="/docfragment/1878796/?formInput=gopalan">A.K. Gopalan v. State of Madras</a></h4>
      <span class="docsource">Supreme Court of India</span>
      <a class="cite_tag">Cites 12</a>
      <a class="cite_tag">Cited by 450</a>
      <div class="headline">Preventive detention and Article 21...</div>
    </article>
    "#;
    let results = scraper.parse_search_html(search_html);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].doc_id, "1878796");
    assert_eq!(results[0].cites_count, 12);
    assert_eq!(results[0].cited_by_count, 450);
}

#[test]
fn test_document_parser_extraction() {
    let parser = DocumentParser::default();
    let doc = parser.parse_html_content("1878796", SAMPLE_JUDGMENT_HTML, false);
    assert!(doc.raw_html.is_none());
    assert_eq!(doc.judgment_date.as_deref(), Some("19 May, 1950"));
    assert_eq!(doc.judgment_date_iso.as_deref(), Some("1950-05-19"));
    assert_eq!(doc.court.as_deref(), Some("Supreme Court of India"));
    assert!(doc.bench.as_deref().unwrap_or("").contains("H.J. Kania"));
    assert!(doc.citations.as_deref().unwrap_or("").contains("1950 AIR 27"));
    assert_eq!(doc.cites_count, 12);
    assert_eq!(doc.cited_by_count, 450);
    assert!(doc.acts.iter().any(|a| a == "Constitution of India"));
    assert!(doc.acts.iter().any(|a| a == "Preventive Detention Act"));
    assert!(doc.acts.iter().any(|a| a == "Bharatiya Nyaya Sanhita"));
    assert!(doc.sections.iter().any(|s| s.contains("Order VII Rule 11")));
    assert!(doc.sections.iter().any(|s| s == "21"));
    assert_eq!(doc.outcome.as_deref(), Some("Petition Dismissed"));
    assert_eq!(
        doc.operative_order.as_deref(),
        Some("Section 14 is declared ultra vires, and the petition dismissed in part.")
    );
    assert_eq!(doc.issues.len(), 2);
    assert!(doc.cited_doc_ids.contains(&"999001".to_string()));
    assert!(doc.cited_doc_ids.contains(&"999002".to_string()));

    let with_html = parser.parse_html_content("1878796", SAMPLE_JUDGMENT_HTML, true);
    assert!(with_html
        .raw_html
        .as_deref()
        .unwrap_or("")
        .contains("ik-clean-document"));
}

#[test]
fn test_storage_pdf_relocation_fts_dates_and_exports() {
    let tmp = TempDir::new().unwrap();
    let parser = DocumentParser::default();
    let mut doc1 = parser.parse_html_content("1878796", SAMPLE_JUDGMENT_HTML, false);

    let storage = StorageManager::open(StorageConfig {
        output_dir: tmp.path().join("corpus"),
        organize_by_judgment_date: true,
        per_doc_subdir: true,
        ..Default::default()
    })
    .unwrap();

    let staging_dir = storage
        .get_doc_dir("1878796", Some("supremecourt"), Some("1950"), None)
        .unwrap();
    let staged_pdf = staging_dir.join("1878796.pdf");
    let mut pdf_bytes = b"%PDF-1.4 ".to_vec();
    pdf_bytes.extend(vec![b'0'; 150]);
    fs::write(&staged_pdf, &pdf_bytes).unwrap();
    doc1.pdf_downloaded = true;
    doc1.pdf_filename = Some("1878796.pdf".into());

    let saved = storage
        .save_document(&doc1, Some("supremecourt"), Some("1950"), Some(&staged_pdf))
        .unwrap();
    let final_pdf = saved.pdf.unwrap();
    assert!(final_pdf.contains("1950/05/19/1878796/1878796.pdf"));
    assert!(std::path::Path::new(&final_pdf).exists());
    assert!(!staged_pdf.exists());

    let html2 = SAMPLE_JUDGMENT_HTML
        .replace("19 May, 1950", "10 August, 2021")
        .replace(
            "A.K. Gopalan vs The State Of Madras",
            "Modern Insolvency Corp vs Union Of India",
        );
    let doc2 = parser.parse_html_content("2021001", &html2, false);
    storage
        .save_document(&doc2, Some("supremecourt"), Some("2021"), None)
        .unwrap();

    let hits_1950 = storage
        .search_local_docs(
            "preventive detention",
            10,
            None,
            None,
            Some("1950-01-01"),
            Some("1950-12-31"),
            true,
        )
        .unwrap();
    assert_eq!(hits_1950.len(), 1);
    assert_eq!(hits_1950[0].doc_id, "1878796");

    let hits_2021 = storage
        .search_local_docs("preventive detention", 10, None, Some(2021), None, None, true)
        .unwrap();
    assert_eq!(hits_2021.len(), 1);
    assert_eq!(hits_2021[0].doc_id, "2021001");

    let graph = storage.get_citation_graph("1878796").unwrap();
    assert_eq!(graph.total_cites, 2);

    let audit = storage.audit_integrity().unwrap();
    assert_eq!(audit.documents, 2);
    assert_eq!(audit.missing_files, 0);

    let csv_path = tmp.path().join("exports").join("docs.csv");
    assert_eq!(storage.export_csv(&csv_path).unwrap(), 2);
    let mut rdr = csv::Reader::from_path(&csv_path).unwrap();
    assert_eq!(rdr.records().count(), 2);

    let emb_path = tmp.path().join("exports").join("chunks.jsonl");
    assert!(storage.export_embeddings_corpus(&emb_path, 400).unwrap() >= 4);
}

#[test]
fn test_legal_research_engine() {
    let parser = DocumentParser::default();
    let doc1 = parser.parse_html_content("1878796", SAMPLE_JUDGMENT_HTML, false);
    let doc2 = parser.parse_html_content(
        "1978001",
        r#"<html><body>
            <h2 class="doc_title">Maneka Gandhi vs Union Of India on 25 January, 1978</h2>
            <h3 class="docsource_main">Supreme Court of India</h3>
            <div class="judgments">
              <p>Personal liberty under Article 21 and Article 19 of the Constitution of India requires fair, just and reasonable procedure established by law, not arbitrary preventive detention.</p>
            </div>
        </body></html>"#,
        false,
    );
    let doc3 = parser.parse_html_content(
        "2019001",
        r#"<html><body>
            <h2 class="doc_title">Apex Shipping Ltd vs Port Trust on 12 March, 2019</h2>
            <h3 class="docsource_main">Bombay High Court</h3>
            <div class="judgments">
              <p>Admiralty jurisdiction over arrest of vessel, maritime lien, cargo salvage, and statutory procedure under the Admiralty Act.</p>
            </div>
        </body></html>"#,
        false,
    );
    let doc4 = parser.parse_html_content(
        "2022001",
        r#"<html><body>
            <h2 class="doc_title">Solar Grid Corp vs Tariff Board on 03 April, 2022</h2>
            <h3 class="docsource_main">Appellate Tribunal</h3>
            <div class="judgments">
              <p>Photovoltaic megawatt grid feed-in tariff calculation for renewable power generators.</p>
            </div>
        </body></html>"#,
        false,
    );

    let engine = LegalResearchEngine::new();
    let topics = engine.classify_topics(&doc1);
    assert!(topics
        .iter()
        .any(|t| t.topic == "Constitutional & Administrative Law"));

    let brief = engine.generate_case_brief(&doc1);
    assert_eq!(brief.doc_id, "1878796");
    assert!(brief.ratio_decidendi.is_some());
    assert!(!brief.precedents_relied.is_empty());

    let similar = engine.compute_document_similarity(&doc1, &[doc1.clone(), doc2, doc3, doc4], 5);
    assert_eq!(similar.len(), 2);
    assert_eq!(similar[0].doc_id, "1978001");
    assert!(similar[0].score > similar[1].score);
}
