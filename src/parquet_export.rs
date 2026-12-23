//! Apache Parquet export (Snappy-compressed) formatted for HuggingFace `datasets`,
//! DuckDB, Polars, and analytical pipelines.

use crate::rag::{decode_f32_vec, HybridRagEngine};
use crate::statute_mapper::map_document_provisions;
use crate::storage::StorageManager;
use anyhow::Result;
use arrow_array::builder::{
    Float32Builder, Int32Builder, Int64Builder, ListBuilder, StringBuilder,
};
use arrow_array::{ArrayRef, RecordBatch};
use arrow_schema::{DataType, Field, Schema};
use parquet::arrow::ArrowWriter;
use parquet::basic::Compression;
use parquet::file::properties::WriterProperties;
use std::fs::{self, File};
use std::path::Path;
use std::sync::Arc;

const BATCH_SIZE: usize = 256;

fn documents_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("doc_id", DataType::Utf8, false),
        Field::new("url", DataType::Utf8, false),
        Field::new("title", DataType::Utf8, false),
        Field::new("court", DataType::Utf8, true),
        Field::new("case_type", DataType::Utf8, true),
        Field::new("case_number", DataType::Utf8, true),
        Field::new("parties", DataType::Utf8, true),
        Field::new("bench", DataType::Utf8, true),
        Field::new("citations", DataType::Utf8, true),
        Field::new("judgment_date", DataType::Utf8, true),
        Field::new("judgment_date_iso", DataType::Utf8, true),
        Field::new("cites_count", DataType::Int64, false),
        Field::new("cited_by_count", DataType::Int64, false),
        Field::new("outcome", DataType::Utf8, true),
        Field::new("operative_order", DataType::Utf8, true),
        Field::new("good_law_signal", DataType::Utf8, false),
        Field::new("acts_json", DataType::Utf8, false),
        Field::new("sections_json", DataType::Utf8, false),
        Field::new("issues_json", DataType::Utf8, false),
        Field::new("statutory_equivalents_json", DataType::Utf8, false),
        Field::new("clean_text", DataType::Utf8, false),
        Field::new("markdown_text", DataType::Utf8, false),
    ]))
}

fn embeddings_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("chunk_id", DataType::Utf8, false),
        Field::new("doc_id", DataType::Utf8, false),
        Field::new("title", DataType::Utf8, false),
        Field::new("court", DataType::Utf8, true),
        Field::new("judgment_date", DataType::Utf8, true),
        Field::new("section_name", DataType::Utf8, false),
        Field::new("chunk_index", DataType::Int32, false),
        Field::new("text", DataType::Utf8, false),
        // Inner field name "item" and nullable=true match ListBuilder::new(Float32Builder::new())
        Field::new(
            "embedding",
            DataType::List(Arc::new(Field::new("item", DataType::Float32, true))),
            false,
        ),
    ]))
}

fn ensure_parent(output_path: &Path) -> Result<()> {
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

/// Export all documents from SQLite into a Snappy-compressed Apache Parquet file.
pub fn export_documents_parquet(storage: &StorageManager, output_path: &Path) -> Result<usize> {
    ensure_parent(output_path)?;
    let schema = documents_schema();
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let file = File::create(output_path)?;
    let mut writer = ArrowWriter::try_new(file, schema.clone(), Some(props))?;

    let docs = storage.get_all_documents(None)?;
    if docs.is_empty() {
        let empty = RecordBatch::new_empty(schema);
        writer.write(&empty)?;
        writer.close()?;
        return Ok(0);
    }

    let total = docs.len();
    for chunk in docs.chunks(BATCH_SIZE) {
        let mut doc_id = StringBuilder::new();
        let mut url = StringBuilder::new();
        let mut title = StringBuilder::new();
        let mut court = StringBuilder::new();
        let mut case_type = StringBuilder::new();
        let mut case_number = StringBuilder::new();
        let mut parties = StringBuilder::new();
        let mut bench = StringBuilder::new();
        let mut citations = StringBuilder::new();
        let mut judgment_date = StringBuilder::new();
        let mut judgment_date_iso = StringBuilder::new();
        let mut cites_count = Int64Builder::new();
        let mut cited_by_count = Int64Builder::new();
        let mut outcome = StringBuilder::new();
        let mut operative_order = StringBuilder::new();
        let mut good_law_signal = StringBuilder::new();
        let mut acts_json = StringBuilder::new();
        let mut sections_json = StringBuilder::new();
        let mut issues_json = StringBuilder::new();
        let mut stat_eq_json = StringBuilder::new();
        let mut clean_text = StringBuilder::new();
        let mut markdown_text = StringBuilder::new();

        for d in chunk {
            let signal = storage
                .get_shepard_report(&d.doc_id)
                .map(|r| r.signal.badge().to_string())
                .unwrap_or_else(|_| crate::shepard::GoodLawSignal::Neutral.badge().to_string());
            let eqs = map_document_provisions(
                &d.acts,
                &d.sections,
                &format!("{} {}", d.title, d.clean_text),
            );

            doc_id.append_value(&d.doc_id);
            url.append_value(&d.url);
            title.append_value(&d.title);
            court.append_option(d.court.as_deref());
            case_type.append_option(d.case_type.as_deref());
            case_number.append_option(d.case_number.as_deref());
            parties.append_option(d.parties.as_deref());
            bench.append_option(d.bench.as_deref());
            citations.append_option(d.citations.as_deref());
            judgment_date.append_option(d.judgment_date.as_deref());
            judgment_date_iso.append_option(d.judgment_date_iso.as_deref());
            cites_count.append_value(d.cites_count as i64);
            cited_by_count.append_value(d.cited_by_count as i64);
            outcome.append_option(d.outcome.as_deref());
            operative_order.append_option(d.operative_order.as_deref());
            good_law_signal.append_value(&signal);
            acts_json.append_value(serde_json::to_string(&d.acts)?);
            sections_json.append_value(serde_json::to_string(&d.sections)?);
            issues_json.append_value(serde_json::to_string(&d.issues)?);
            stat_eq_json.append_value(serde_json::to_string(&eqs)?);
            clean_text.append_value(&d.clean_text);
            markdown_text.append_value(&d.markdown_text);
        }

        let columns: Vec<ArrayRef> = vec![
            Arc::new(doc_id.finish()),
            Arc::new(url.finish()),
            Arc::new(title.finish()),
            Arc::new(court.finish()),
            Arc::new(case_type.finish()),
            Arc::new(case_number.finish()),
            Arc::new(parties.finish()),
            Arc::new(bench.finish()),
            Arc::new(citations.finish()),
            Arc::new(judgment_date.finish()),
            Arc::new(judgment_date_iso.finish()),
            Arc::new(cites_count.finish()),
            Arc::new(cited_by_count.finish()),
            Arc::new(outcome.finish()),
            Arc::new(operative_order.finish()),
            Arc::new(good_law_signal.finish()),
            Arc::new(acts_json.finish()),
            Arc::new(sections_json.finish()),
            Arc::new(issues_json.finish()),
            Arc::new(stat_eq_json.finish()),
            Arc::new(clean_text.finish()),
            Arc::new(markdown_text.finish()),
        ];

        let batch = RecordBatch::try_new(schema.clone(), columns)?;
        writer.write(&batch)?;
    }

    writer.close()?;
    Ok(total)
}

/// Export chunked judgments and their `List<Float32>` dense vectors to Snappy-compressed Parquet.
pub fn export_embeddings_parquet(
    storage: &StorageManager,
    output_path: &Path,
    max_chunk_chars: usize,
) -> Result<usize> {
    ensure_parent(output_path)?;
    // Ensure every stored document has chunks and dense embeddings indexed
    let _ = HybridRagEngine::default().index_all(storage, max_chunk_chars, false)?;

    type EmbedRow = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        i32,
        String,
        Vec<f32>,
    );
    let rows: Vec<EmbedRow> = {
        let conn = storage.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT chunk_id, doc_id, title, court, judgment_date_iso, section_name, chunk_index, text, embedding
             FROM document_chunks
             ORDER BY doc_id ASC, chunk_index ASC",
        )?;
        let out = stmt
            .query_map([], |r| {
                let blob: Vec<u8> = r.get(8)?;
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get::<_, i64>(6)? as i32,
                    r.get(7)?,
                    decode_f32_vec(&blob),
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        out
    };

    let schema = embeddings_schema();
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let file = File::create(output_path)?;
    let mut writer = ArrowWriter::try_new(file, schema.clone(), Some(props))?;

    if rows.is_empty() {
        let empty = RecordBatch::new_empty(schema);
        writer.write(&empty)?;
        writer.close()?;
        return Ok(0);
    }

    let total = rows.len();
    for chunk in rows.chunks(BATCH_SIZE) {
        let mut chunk_id = StringBuilder::new();
        let mut doc_id = StringBuilder::new();
        let mut title = StringBuilder::new();
        let mut court = StringBuilder::new();
        let mut judgment_date = StringBuilder::new();
        let mut section_name = StringBuilder::new();
        let mut chunk_index = Int32Builder::new();
        let mut text = StringBuilder::new();
        let mut embedding = ListBuilder::new(Float32Builder::new());

        for r in chunk {
            chunk_id.append_value(&r.0);
            doc_id.append_value(&r.1);
            title.append_value(&r.2);
            court.append_option(r.3.as_deref());
            judgment_date.append_option(r.4.as_deref());
            section_name.append_value(&r.5);
            chunk_index.append_value(r.6);
            text.append_value(&r.7);
            for &v in &r.8 {
                embedding.values().append_value(v);
            }
            embedding.append(true);
        }

        let columns: Vec<ArrayRef> = vec![
            Arc::new(chunk_id.finish()),
            Arc::new(doc_id.finish()),
            Arc::new(title.finish()),
            Arc::new(court.finish()),
            Arc::new(judgment_date.finish()),
            Arc::new(section_name.finish()),
            Arc::new(chunk_index.finish()),
            Arc::new(text.finish()),
            Arc::new(embedding.finish()),
        ];

        let batch = RecordBatch::try_new(schema.clone(), columns)?;
        writer.write(&batch)?;
    }

    writer.close()?;
    Ok(total)
}
