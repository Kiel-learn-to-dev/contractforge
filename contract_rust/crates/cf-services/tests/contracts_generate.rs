use cf_db::{clock::FixedClock, paths::DataPaths, store::Store};
use cf_services::{
    Ctx, ServiceError,
    contracts::generate::{AttachmentOutput, generate_docx, generate_docx_with},
};
use chrono::{NaiveDate, NaiveDateTime};

fn context(root: &std::path::Path) -> Ctx {
    let db = cf_testkit::seeded_db(root).expect("seed");
    let store = Store::load(db).expect("load");
    let clock = FixedClock {
        date: NaiveDate::from_ymd_opt(2026, 3, 24).expect("date"),
        utc: NaiveDateTime::parse_from_str("2026-03-24 04:40:37", "%Y-%m-%d %H:%M:%S").expect("dt"),
        local: NaiveDateTime::parse_from_str("2026-03-24 11:40:37", "%Y-%m-%d %H:%M:%S")
            .expect("dt"),
    };
    Ctx::new(store, DataPaths::new(root), Box::new(clock))
}

#[test]
fn generate_docx_transitions_draft_regenerates_cleanly_creates_bundle_and_fails_on_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = context(dir.path());

    // 1. Draft -> Generated + file contains contract number
    let first = generate_docx(&mut ctx, 1, &[]).expect("generate first");
    assert!(first.file_path.is_file());
    assert_eq!(ctx.store().contracts[&1].status.as_str(), "Generated");
    assert!(
        ctx.store()
            .events
            .values()
            .any(|e| e.contract_id == 1 && e.event_type == "generated")
    );
    let bytes = std::fs::read(&first.file_path).expect("read docx");
    let texts = cf_docx::inspect::docx_texts(&bytes)
        .expect("inspect docx")
        .into_values()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(texts.contains("01/G1/2026"));

    // 2. Regenerate with attachment -> old file removed if distinct name (advance clock or check bundle), status stays Generated
    // Move clock forward 1 minute so make_output_filename produces a distinct filename or verify same/replaced file
    let second = generate_docx(&mut ctx, 1, &[2]).expect("regenerate with attachment");
    assert!(second.file_path.is_file());
    assert_eq!(second.attachments_count, 1);
    let bundle = second.bundle_path.expect("bundle zip");
    assert!(bundle.is_file());
    assert_eq!(ctx.store().contracts[&1].status.as_str(), "Generated");
    if first.file_path != second.file_path {
        assert!(!first.file_path.exists());
    }

    // 3. Missing template file -> FileMissing and leaves contract 2 untouched
    ctx.store_mut()
        .templates
        .get_mut(&1)
        .expect("tpl 1")
        .file_path = Some("assets/does_not_exist.docx".into());
    let before_status = ctx.store().contracts[&2].status.clone();
    let err = generate_docx(&mut ctx, 2, &[]).expect_err("missing template file");
    assert!(matches!(err, ServiceError::FileMissing(_)));
    assert_eq!(ctx.store().contracts[&2].status, before_status);
    assert!(ctx.store().contracts[&2].output_file_path.is_none());
}

#[test]
fn merged_output_puts_contract_and_attachments_in_one_docx_without_zip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = context(dir.path());

    let plain = generate_docx(&mut ctx, 1, &[]).expect("contract only");
    let plain_bytes = std::fs::read(&plain.file_path).expect("read contract");
    let plain_sections = String::from_utf8_lossy(
        &cf_docx::Package::read(&plain_bytes)
            .and_then(|package| {
                let index = package.entry_index("word/document.xml").expect("document");
                package.read_entry(index)
            })
            .expect("document.xml"),
    )
    .matches("<w:sectPr")
    .count();

    let merged = generate_docx_with(&mut ctx, 1, &[2], AttachmentOutput::Merged)
        .expect("merged with attachment");
    assert!(merged.bundle_path.is_none(), "chế độ gộp không tạo ZIP");
    assert_eq!(merged.attachments_count, 1);
    assert!(merged.file_path.is_file());
    let bytes = std::fs::read(&merged.file_path).expect("read merged");
    let package = cf_docx::Package::read(&bytes).expect("merged is a docx");
    let index = package.entry_index("word/document.xml").expect("document");
    let document = String::from_utf8(package.read_entry(index).expect("read")).expect("utf8");
    assert!(
        document.matches("<w:sectPr").count() > plain_sections,
        "file gộp phải có thêm section cho văn bản kèm theo"
    );
    assert!(
        !dir.path().join("outputs/bundles/1").exists()
            || std::fs::read_dir(dir.path().join("outputs/bundles/1"))
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(true)
    );
    assert_eq!(ctx.store().contracts[&1].status.as_str(), "Generated");
}
