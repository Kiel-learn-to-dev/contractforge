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

#[test]
fn exact_layout_legacy_templates_keep_prelaid_party_a_rows_skip_duplicate_minutes_and_zip_others() {
    for (code, file_name) in [
        ("TPL-YTCS-DEFAULT", "template_YTCS.docx"),
        ("TPL-HSSK-DEFAULT", "template_HSSK.docx"),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut ctx = context(dir.path());
        let template_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/default_templates")
            .join(file_name);
        let template = ctx.store_mut().templates.get_mut(&1).expect("template");
        template.code = code.into();
        template.file_path = Some(template_path.to_string_lossy().into_owned());

        let customer = ctx.store_mut().customers.get_mut(&1).expect("customer");
        customer.tax_code = Some("TAX-CODE-TEST".into());
        customer.bank_account = Some("BANK-ACCOUNT-TEST".into());
        customer.bank_name = Some("BANK-NAME-TEST".into());
        customer.beneficiary_name = Some("BENEFICIARY-TEST".into());
        customer.budget_relation_code = Some("BUDGET-CODE-TEST".into());

        let source = std::fs::read(&template_path).expect("read template");
        let compiled = cf_docx::Template::compile(&source).expect("compile template");
        let render_data = cf_services::contracts::render::render_data_for(ctx.store(), 1, 1)
            .expect("render data");
        let expected = compiled
            .render(&render_data)
            .expect("render without injected rows");
        let expected_document = document_xml(&expected);

        // Biên bản nghiệm thu riêng của nhóm trùng với phần mẫu cũ đã có: bỏ, không ra ZIP.
        let duplicate = generate_docx_with(&mut ctx, 1, &[2], AttachmentOutput::Merged)
            .expect("generate exact-layout contract");
        assert_eq!(duplicate.attachments_count, 0, "{code}");
        assert_eq!(duplicate.skipped_attachments, 1, "{code}");
        assert!(duplicate.bundle_path.is_none(), "{code}");

        // Văn bản loại "Khác" không có trong mẫu cũ nên vẫn sinh kèm trong ZIP.
        // Ghi xuống DB vì mỗi lần sinh đều nạp lại store từ DB.
        let store = ctx.store_mut();
        store
            .conn
            .execute(
                "UPDATE contract_templates SET code = ?1, file_path = ?2 WHERE id = 1",
                rusqlite::params![code, template_path.to_string_lossy()],
            )
            .expect("persist legacy template");
        store
            .conn
            .execute(
                "UPDATE contract_templates SET contract_type = 'Khác' WHERE id = 2",
                [],
            )
            .expect("persist attachment type");
        store.reload().expect("reload");
        let result = generate_docx_with(&mut ctx, 1, &[2], AttachmentOutput::Merged)
            .expect("generate exact-layout contract");

        assert_eq!(result.attachments_count, 1, "{code}");
        assert_eq!(result.skipped_attachments, 0, "{code}");
        let bundle_path = result.bundle_path.expect("attachments remain in a ZIP");
        assert!(bundle_path.is_file(), "{code}");
        let generated = std::fs::read(&result.file_path).expect("read contract");
        let generated_document = document_xml(&generated);
        assert_eq!(
            generated_document.matches("<w:tr").count(),
            expected_document.matches("<w:tr").count(),
            "{code} must not gain Party A rows"
        );
        assert_eq!(generated_document.matches("<w:sectPr").count(), 1, "{code}");
    }
}

#[test]
fn merged_contract_template_with_minutes_headings_skips_preselected_group_minutes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = context(dir.path());
    let body = [
        "HỢP ĐỒNG",
        "Số: {{CONTRACT_NUMBER}}",
        "- Biên bản nghiệm thu Dịch vụ và đưa vào sử dụng;",
        "BIÊN BẢN",
        "BÀN GIAO VÀ NGHIỆM THU",
        "BIÊN BẢN",
        "THANH LÝ HỢP ĐỒNG CUNG CẤP DỊCH VỤ",
    ]
    .iter()
    .map(|text| format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"))
    .collect::<String>();
    let template_path = dir.path().join("merged_contract.docx");
    std::fs::write(&template_path, cf_testkit::make_docx(&body)).expect("write template");
    let store = ctx.store_mut();
    store
        .conn
        .execute(
            "UPDATE contract_templates SET code = 'TPL-MERGED', file_path = ?1 WHERE id = 1",
            rusqlite::params![template_path.to_string_lossy()],
        )
        .expect("persist merged template");
    store.reload().expect("reload");

    // Template 2 là biên bản "Nghiệm thu" của nhóm G1, mặc định được tick: trùng với
    // phần biên bản có sẵn trong mẫu gộp nên phải bỏ.
    let result = generate_docx_with(&mut ctx, 1, &[2], AttachmentOutput::Merged)
        .expect("generate merged contract");
    assert_eq!(result.attachments_count, 0);
    assert_eq!(result.skipped_attachments, 1);
    assert!(result.bundle_path.is_none());
    let document = document_xml(&std::fs::read(&result.file_path).expect("read output"));
    assert_eq!(
        document.matches("<w:sectPr").count(),
        0,
        "không ghép thêm văn bản"
    );
    assert!(document.contains("01/G1/2026"));
}

fn document_xml(bytes: &[u8]) -> String {
    let package = cf_docx::Package::read(bytes).expect("DOCX package");
    let index = package.entry_index("word/document.xml").expect("document");
    String::from_utf8(package.read_entry(index).expect("read document")).expect("utf8")
}

#[test]
fn regenerate_overwrites_the_same_file_with_current_customer_info() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = context(dir.path());
    let first = generate_docx(&mut ctx, 1, &[]).expect("generate first");
    let customer_id = ctx.store().contracts[&1].customer_id;
    let name = "CÔNG TY TÊN MỚI SAU KHI SỬA".to_owned();
    ctx.store_mut()
        .customers
        .get_mut(&customer_id)
        .expect("customer")
        .legal_name = name.clone();

    let second = generate_docx(&mut ctx, 1, &[]).expect("regenerate");
    assert_eq!(second.file_path, first.file_path);
    assert_eq!(second.file_name, first.file_name);
    assert_eq!(
        ctx.store().contracts[&1].output_file_path.as_deref(),
        Some(first.file_path.to_string_lossy().as_ref())
    );
    let files = std::fs::read_dir(&ctx.paths().output_contracts)
        .expect("dir")
        .count();
    assert_eq!(files, 1, "không được sinh thêm file hoặc để lại file tạm");
    let bytes = std::fs::read(&second.file_path).expect("read docx");
    let texts = cf_docx::inspect::docx_texts(&bytes)
        .expect("inspect docx")
        .into_values()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        texts.to_lowercase().contains(&name.to_lowercase()) || texts.contains(&name),
        "{}",
        &texts[..texts.len().min(600)]
    );
}
