use cf_services::{
    assets::default_template_bytes,
    quotations::layouts::{LAYOUT_FILES, ensure_layout_files, layout_template_bytes},
};

#[test]
fn ensure_copies_missing_defaults_and_keeps_existing_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("quote_layouts");

    assert_eq!(ensure_layout_files(&target).unwrap(), LAYOUT_FILES.len());
    for name in LAYOUT_FILES {
        assert_eq!(
            std::fs::read(target.join(name)).unwrap(),
            default_template_bytes(name).unwrap()
        );
    }

    std::fs::write(target.join(LAYOUT_FILES[0]), b"user edit").unwrap();
    std::fs::remove_file(target.join(LAYOUT_FILES[1])).unwrap();
    assert_eq!(ensure_layout_files(&target).unwrap(), 1);
    assert_eq!(
        std::fs::read(target.join(LAYOUT_FILES[0])).unwrap(),
        b"user edit"
    );
}

#[test]
fn custom_layout_file_replaces_the_default() {
    let dir = tempfile::tempdir().expect("tempdir");
    let name = LAYOUT_FILES[0];

    // Chưa có file riêng: dùng bản mặc định.
    assert_eq!(
        layout_template_bytes(dir.path(), name).unwrap(),
        default_template_bytes(name).unwrap()
    );

    // File riêng hợp lệ: được dùng thay bản mặc định.
    let custom = default_template_bytes(LAYOUT_FILES[1]).unwrap();
    std::fs::write(dir.path().join(name), &custom).unwrap();
    assert_eq!(layout_template_bytes(dir.path(), name).unwrap(), custom);
}

#[test]
fn broken_or_unknown_layout_is_rejected_with_a_clear_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let name = LAYOUT_FILES[0];
    std::fs::write(dir.path().join(name), b"not a docx").unwrap();

    let error = layout_template_bytes(dir.path(), name).unwrap_err();
    assert!(
        error.user_message().contains(name),
        "{}",
        error.user_message()
    );

    assert!(layout_template_bytes(dir.path(), "../evil.docx").is_err());
}
