//! Axum 0.8 REST API and embedded single-page Legal AI Explorer web UI.

use crate::ai_research::LegalResearchEngine;
use crate::config::StorageConfig;
use crate::rag::{HybridRagEngine, RagQueryOptions, RagSearchMode};
use crate::statute_mapper::parse_and_lookup;
use crate::storage::StorageManager;
use anyhow::Result;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Json},
    routing::get,
    Router,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::info;

#[derive(Clone)]
pub struct AppState {
    pub output_dir: Arc<PathBuf>,
}

impl AppState {
    fn open_storage(&self) -> Result<StorageManager> {
        StorageManager::open(StorageConfig {
            output_dir: (*self.output_dir).clone(),
            ..Default::default()
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct SearchParams {
    pub q: Option<String>,
    pub mode: Option<String>,
    pub limit: Option<usize>,
    pub court: Option<String>,
    pub year: Option<i32>,
    pub expand_statutes: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct StatuteParams {
    pub q: Option<String>,
}

fn api_error(status: StatusCode, msg: impl Into<String>) -> axum::response::Response {
    (status, Json(serde_json::json!({ "error": msg.into() }))).into_response()
}

/// Build the Axum 0.8 [`Router`] using curly-brace `{doc_id}` route parameters.
pub fn build_router(output_dir: PathBuf) -> Router {
    let state = AppState {
        output_dir: Arc::new(output_dir),
    };
    Router::new()
        .route("/", get(serve_index))
        .route("/api/stats", get(api_stats))
        .route("/api/search", get(api_search))
        .route("/api/docs/{doc_id}", get(api_doc))
        .route("/api/docs/{doc_id}/brief", get(api_doc_brief))
        .route("/api/docs/{doc_id}/graph", get(api_doc_graph))
        .route("/api/docs/{doc_id}/shepard", get(api_doc_shepard))
        .route("/api/statutes/map", get(api_statute_map))
        .with_state(state)
}

/// Launch the Axum HTTP explorer server bound to `host:port`.
pub async fn serve(output_dir: PathBuf, host: &str, port: u16) -> Result<()> {
    let addr = format!("{}:{}", host, port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!("Indian Kanoon Legal AI Explorer listening at http://{}", addr);
    let router = build_router(output_dir);
    axum::serve(listener, router).await?;
    Ok(())
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn api_stats(State(state): State<AppState>) -> axum::response::Response {
    match state.open_storage().and_then(|s| s.get_stats()) {
        Ok(stats) => Json(stats).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_search(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> axum::response::Response {
    let query = params.q.unwrap_or_default().trim().to_string();
    if query.is_empty() {
        return Json(serde_json::json!({ "query": "", "hits": [] })).into_response();
    }
    let storage = match state.open_storage() {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let mode = RagSearchMode::parse(params.mode.as_deref().unwrap_or("hybrid"));
    let opts = RagQueryOptions {
        limit: params.limit.unwrap_or(10).clamp(1, 50),
        court: params.court.filter(|s| !s.trim().is_empty()),
        year: params.year,
        expand_statutes: params.expand_statutes.unwrap_or(true),
        rrf_k: 60.0,
    };
    let engine = HybridRagEngine::default();
    match engine.search(&storage, &query, mode, &opts) {
        Ok(hits) => Json(serde_json::json!({
            "query": query,
            "mode": mode,
            "hits": hits,
        }))
        .into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_doc(
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
) -> axum::response::Response {
    let storage = match state.open_storage() {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match storage.get_document_data(&doc_id) {
        Ok(Some(doc)) => Json(doc).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, format!("Document '{}' not found", doc_id)),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_doc_brief(
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
) -> axum::response::Response {
    let storage = match state.open_storage() {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match storage.get_document_data(&doc_id) {
        Ok(Some(doc)) => {
            let shepard = storage.get_shepard_report(&doc_id).ok();
            let mut brief = LegalResearchEngine::new()
                .generate_case_brief_with_shepard(&doc, shepard.as_ref());
            brief.grounded_synthesis = storage.get_synthesis(&doc_id).ok().flatten();
            Json(brief).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, format!("Document '{}' not found", doc_id)),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_doc_graph(
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
) -> axum::response::Response {
    let storage = match state.open_storage() {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match storage.get_citation_graph(&doc_id) {
        Ok(graph) => Json(graph).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_doc_shepard(
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
) -> axum::response::Response {
    let storage = match state.open_storage() {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match storage.get_shepard_report(&doc_id) {
        Ok(rep) => Json(rep).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn api_statute_map(Query(params): Query<StatuteParams>) -> axum::response::Response {
    let q = params.q.unwrap_or_default();
    let mappings = parse_and_lookup(&q);
    Json(serde_json::json!({
        "query": q,
        "mappings": mappings,
    }))
    .into_response()
}

const INDEX_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Indian Kanoon Legal AI Explorer</title>
<style>
  :root {
    --bg: #0f172a; --surface: #1e293b; --border: #334155;
    --text: #e2e8f0; --muted: #94a3b8; --accent: #38bdf8;
    --good: #22c55e; --warn: #f59e0b; --bad: #ef4444;
  }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); }
  header { padding: 18px 28px; border-bottom: 1px solid var(--border); display: flex; justify-content: space-between; align-items: center; }
  header h1 { margin: 0; font-size: 1.25rem; color: var(--accent); }
  main { max-width: 1120px; margin: 0 auto; padding: 24px; display: grid; gap: 20px; }
  .card { background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: 18px; }
  .search-row { display: flex; gap: 10px; flex-wrap: wrap; }
  input, select, button { background: #0b1220; color: var(--text); border: 1px solid var(--border); border-radius: 8px; padding: 10px 12px; font-size: 0.95rem; }
  input[type="text"] { flex: 1; min-width: 240px; }
  button { background: var(--accent); color: #0b1220; font-weight: 600; cursor: pointer; border: none; }
  .chips { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px; }
  .chip { background: #0b1220; border: 1px solid var(--border); padding: 4px 10px; border-radius: 999px; font-size: 0.8rem; color: var(--accent); }
  .hit { border-left: 3px solid var(--accent); padding: 12px 14px; margin-bottom: 12px; background: #162033; border-radius: 0 8px 8px 0; cursor: pointer; }
  .hit:hover { border-left-color: #7dd3fc; }
  .badge { font-size: 0.72rem; padding: 2px 8px; border-radius: 999px; font-weight: 700; background: #334155; }
  .grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 18px; }
  @media (max-width: 820px) { .grid2 { grid-template-columns: 1fr; } }
  pre { white-space: pre-wrap; font-size: 0.85rem; color: #cbd5e1; max-height: 360px; overflow: auto; }
  svg { width: 100%; height: 240px; background: #0b1220; border-radius: 8px; border: 1px solid var(--border); }
</style>
</head>
<body>
<header>
  <h1>Indian Kanoon Legal AI Explorer (Rust)</h1>
  <div id="stats" style="color:var(--muted);font-size:0.85rem;">Loading stats...</div>
</header>
<main>
  <section class="card">
    <div class="search-row">
      <input id="q" type="text" placeholder="Search judgments, e.g. 'Section 302 IPC murder' or 'Article 21 liberty'..." />
      <select id="mode">
        <option value="hybrid">Hybrid (RRF)</option>
        <option value="bm25">BM25 Only</option>
        <option value="dense">Dense Vector</option>
      </select>
      <label style="display:flex;align-items:center;gap:6px;font-size:0.85rem;color:var(--muted);">
        <input id="expand" type="checkbox" checked /> IPC/BNS Expand
      </label>
      <button onclick="runSearch()">Search</button>
    </div>
    <div id="chips" class="chips"></div>
  </section>

  <div class="grid2">
    <section class="card">
      <h3 style="margin-top:0">Search Results</h3>
      <div id="results" style="color:var(--muted);">Run a query to explore indexed judgments.</div>
    </section>

    <section class="card">
      <h3 style="margin-top:0">Case Brief &amp; Citation Graph</h3>
      <div id="detail" style="color:var(--muted);">Select a search hit to inspect its brief, Shepard status, and citation graph.</div>
      <svg id="graphSvg" viewBox="0 0 460 240" style="margin-top:12px;"></svg>
    </section>
  </div>

  <section class="card">
    <h3 style="margin-top:0">IPC / CrPC / IEA &harr; BNS / BNSS / BSA Cross-Mapper</h3>
    <div class="search-row">
      <input id="statuteQ" type="text" placeholder="e.g. u/s 482 CrPC, Section 65B IEA, BNS 103" />
      <button onclick="mapStatute()">Map</button>
    </div>
    <div id="statuteOut" style="margin-top:10px;font-size:0.9rem;color:var(--muted);"></div>
  </section>
</main>
<script>
async function loadStats(){
  const r = await fetch('/api/stats'); const d = await r.json();
  document.getElementById('stats').textContent = `${d.total_documents} docs | ${d.total_pdfs} PDFs`;
}
async function runSearch(){
  const q = document.getElementById('q').value.trim();
  if(!q) return;
  const mode = document.getElementById('mode').value;
  const expand = document.getElementById('expand').checked;
  const r = await fetch(`/api/search?q=${encodeURIComponent(q)}&mode=${mode}&expand_statutes=${expand}&limit=10`);
  const d = await r.json();
  const chips = document.getElementById('chips');
  chips.innerHTML = '';
  const seen = new Set();
  (d.hits || []).forEach(h => (h.expanded_statutes || []).forEach(s => {
    if(!seen.has(s)){ seen.add(s); const el = document.createElement('span'); el.className='chip'; el.textContent=s; chips.appendChild(el); }
  }));
  const box = document.getElementById('results');
  if(!d.hits || !d.hits.length){ box.textContent='No matching chunks found.'; return; }
  box.innerHTML = d.hits.map(h => `
    <div class="hit" onclick="openDoc('${h.doc_id}')">
      <div style="display:flex;justify-content:space-between;gap:8px;">
        <strong>${h.title}</strong>
        <span class="badge">${h.good_law_signal}</span>
      </div>
      <div style="font-size:0.78rem;color:var(--muted);margin:4px 0;">
        #${h.doc_id} &bull; ${h.court || 'Unknown'} &bull; RRF ${h.rrf_score}
        ${h.bm25_rank ? ` &bull; BM25 #${h.bm25_rank}` : ''}
        ${h.dense_rank ? ` &bull; Vec #${h.dense_rank} (${h.dense_similarity})` : ''}
      </div>
      <div style="font-size:0.86rem;">${h.text_snippet}</div>
    </div>
  `).join('');
}
async function openDoc(id){
  const [br, gr] = await Promise.all([
    fetch(`/api/docs/${encodeURIComponent(id)}/brief`).then(x => x.json()),
    fetch(`/api/docs/${encodeURIComponent(id)}/graph`).then(x => x.json()),
  ]);
  document.getElementById('detail').innerHTML = `
    <div><strong>${br.title}</strong></div>
    <div style="color:var(--accent);font-size:0.84rem;margin:4px 0;">${br.good_law_signal || ''} ${br.shepard_warning ? '— ' + br.shepard_warning : ''}</div>
    <div style="font-size:0.85rem;margin-top:6px;">${br.executive_summary || ''}</div>
    ${br.ratio_decidendi ? `<pre>Ratio: ${br.ratio_decidendi}</pre>` : ''}
    ${br.statutory_equivalents && br.statutory_equivalents.length ? `<div class="chips">${br.statutory_equivalents.map(x=>`<span class="chip">${x}</span>`).join('')}</div>` : ''}
  `;
  renderGraph(gr);
}
function renderGraph(gr){
  const svg = document.getElementById('graphSvg');
  svg.innerHTML = '';
  const cx = 230, cy = 120;
  const ns = 'http://www.w3.org/2000/svg';
  function el(tag, attrs, text){
    const n = document.createElementNS(ns, tag);
    Object.entries(attrs).forEach(([k,v]) => n.setAttribute(k, v));
    if(text) n.textContent = text;
    return n;
  }
  const cites = (gr.cites || []).slice(0, 6);
  const citedBy = (gr.cited_by || []).slice(0, 6);
  cites.forEach((c, i) => {
    const y = 30 + i * 35;
    svg.appendChild(el('line', {x1:cx, y1:cy, x2:390, y2:y, stroke:'#38bdf8', 'stroke-width':1.5}));
    svg.appendChild(el('circle', {cx:390, cy:y, r:8, fill:'#0284c7'}));
    svg.appendChild(el('text', {x:378, y:y+4, fill:'#e2e8f0', 'font-size':10, 'text-anchor':'end'}, `#${c.doc_id}`));
  });
  citedBy.forEach((c, i) => {
    const y = 30 + i * 35;
    svg.appendChild(el('line', {x1:70, y1:y, x2:cx, y2:cy, stroke: c.treatment==='overruled' ? '#ef4444' : '#22c55e', 'stroke-width':1.5}));
    svg.appendChild(el('circle', {cx:70, cy:y, r:8, fill: c.treatment==='overruled' ? '#ef4444' : '#16a34a'}));
    svg.appendChild(el('text', {x:82, y:y+4, fill:'#e2e8f0', 'font-size':10}, `#${c.doc_id} (${c.treatment||'cited'})`));
  });
  svg.appendChild(el('circle', {cx, cy, r:16, fill:'#38bdf8'}));
  svg.appendChild(el('text', {x:cx, y:cy+4, fill:'#0b1220', 'font-size':10, 'font-weight':'bold', 'text-anchor':'middle'}, gr.root.doc_id));
}
async function mapStatute(){
  const q = document.getElementById('statuteQ').value.trim();
  if(!q) return;
  const d = await fetch(`/api/statutes/map?q=${encodeURIComponent(q)}`).then(x => x.json());
  const out = document.getElementById('statuteOut');
  if(!d.mappings.length){ out.textContent = 'No mappings found.'; return; }
  out.innerHTML = d.mappings.map(m => `<div style="margin-bottom:6px;"><strong>${m.query_code} ${m.query_section}</strong> &harr; <strong>${m.equivalent_code} ${m.equivalent_section}</strong> — ${m.title}</div>`).join('');
}
loadStats();
</script>
</body>
</html>
"##;
