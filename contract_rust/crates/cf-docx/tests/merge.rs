use std::{
    collections::BTreeSet,
    io::{Cursor, Write},
};

use cf_docx::{Package, inspect, merge_documents, xml};
use zip::{ZipWriter, write::SimpleFileOptions};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

struct Spec<'a> {
    text: &'a str,
    style_body: &'a str, // nội dung style "Body" (khác nhau giữa các tệp)
    footer: &'a str,
    margin: u32,
}

fn build(spec: &Spec) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p><w:pPr><w:pStyle w:val="Body"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>{}</w:t></w:r></w:p><w:sectPr><w:footerReference w:type="default" r:id="rId9"/><w:pgSz w:w="11907" w:h="16840"/><w:pgMar w:top="{m}" w:right="{m}" w:bottom="{m}" w:left="{m}"/></w:sectPr></w:body></w:document>"#,
        spec.text,
        m = spec.margin
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="{}"/></w:rPr></w:style></w:styles>"#,
        spec.style_body
    );
    let numbering = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="0"><w:nsid w:val="AAAA0000"/><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    );
    let footer = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:ftr xmlns:w="{W}" xmlns:r="{R}"><w:p><w:hyperlink r:id="rId1"><w:r><w:t>{}</w:t></w:r></w:hyperlink></w:p></w:ftr>"#,
        spec.footer
    );
    let entries: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>"#.to_owned()),
        ("_rels/.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="{R}/footer" Target="footer1.xml"/></Relationships>"#)),
        ("word/styles.xml", styles),
        ("word/numbering.xml", numbering),
        ("word/footer1.xml", footer),
        ("word/_rels/footer1.xml.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/hyperlink" Target="https://example.test/x" TargetMode="External"/></Relationships>"#)),
    ];
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in entries {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn entry(bytes: &[u8], name: &str) -> String {
    let package = Package::read(bytes).unwrap();
    let index = package
        .entry_index(name)
        .unwrap_or_else(|| panic!("thiếu {name}"));
    String::from_utf8(package.read_entry(index).unwrap()).unwrap()
}

#[test]
fn merges_sections_styles_numbering_and_footers() {
    let first = build(&Spec {
        text: "MOT",
        style_body: "22",
        footer: "FOOT-A",
        margin: 850,
    });
    let second = build(&Spec {
        text: "HAI",
        style_body: "24",
        footer: "FOOT-B",
        margin: 720,
    });
    let third = build(&Spec {
        text: "BA",
        style_body: "26",
        footer: "FOOT-C",
        margin: 600,
    });
    let merged = merge_documents(&[first, second, third]).unwrap();

    // Mọi phần XML đều parse được.
    let package = Package::read(&merged).unwrap();
    for name in package.entries() {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            xml::parse(&entry(&merged, name).into_bytes())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }

    // Ba văn bản đủ thứ tự, ba section (hai sectPr trong đoạn + một cuối thân).
    let document = entry(&merged, "word/document.xml");
    let (one, two, three) = (
        document.find("MOT").unwrap(),
        document.find("HAI").unwrap(),
        document.find("BA<").unwrap(),
    );
    assert!(one < two && two < three);
    assert_eq!(document.matches("<w:sectPr").count(), 3);
    assert!(document.contains(r#"w:left="850""#) && document.contains(r#"w:left="720""#));
    assert!(document.contains(r#"w:left="600""#));
    assert!(inspect::docx_texts(&merged).unwrap()["word/document.xml"].len() >= 5);

    // Style xung đột được đổi tên, tài liệu sau dùng bản của nó.
    let styles = entry(&merged, "word/styles.xml");
    assert!(styles.contains(r#"w:styleId="Body_m1""#) && styles.contains(r#"w:styleId="Body_m2""#));
    assert!(document.contains(r#"w:pStyle w:val="Body_m1""#));
    assert!(document.contains(r#"w:pStyle w:val="Body_m2""#));
    assert!(styles.contains(r#"<w:basedOn w:val="Normal"/>"#));

    // numId/abstractNumId không trùng; nsid trùng đã bị bỏ.
    let numbering = entry(&merged, "word/numbering.xml");
    let ids: BTreeSet<_> = numbering
        .match_indices(r#"<w:num w:numId=""#)
        .map(|(at, _)| numbering[at..].split('"').nth(1).unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 3, "{numbering}");
    assert!(
        document.contains(r#"<w:numId w:val="3"/>"#)
            && document.contains(r#"<w:numId w:val="5"/>"#)
    );
    assert_eq!(numbering.matches("w:nsid").count(), 1);
    assert!(numbering.find("<w:abstractNum ").unwrap() < numbering.find("<w:num ").unwrap());

    // Footer của mỗi tệp được giữ riêng, kèm quan hệ liên kết ngoài.
    assert!(entry(&merged, "word/footer1_m1.xml").contains("FOOT-B"));
    assert!(entry(&merged, "word/footer1_m2.xml").contains("FOOT-C"));
    assert!(entry(&merged, "word/footer1.xml").contains("FOOT-A"));
    assert!(entry(&merged, "word/_rels/footer1_m1.xml.rels").contains("https://example.test/x"));
    let rels = entry(&merged, "word/_rels/document.xml.rels");
    assert!(rels.contains(r#"Id="m1rId9""#) && rels.contains(r#"Target="footer1_m1.xml""#));
    assert!(document.contains(r#"r:id="m1rId9""#) && document.contains(r#"r:id="m2rId9""#));
    let types = entry(&merged, "[Content_Types].xml");
    assert!(types.contains("/word/footer1_m1.xml") && types.contains("/word/footer1_m2.xml"));
}

#[test]
fn single_document_is_returned_unchanged() {
    let only = build(&Spec {
        text: "MOT",
        style_body: "22",
        footer: "F",
        margin: 850,
    });
    assert_eq!(merge_documents(std::slice::from_ref(&only)).unwrap(), only);
    assert!(merge_documents(&[]).is_err());
}

#[test]
fn merges_real_sample_templates() {
    let dir = cf_testkit::fixture_path("../assets/default_templates");
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
    let docs = vec![
        read("sample_service_contract.docx"),
        read("sample_form_08a.docx"),
        read("sample_request_letter.docx"),
    ];
    let merged = merge_documents(&docs).unwrap();
    let package = Package::read(&merged).unwrap();
    for name in package.entries() {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            xml::parse(&entry(&merged, name).into_bytes())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
    let document = entry(&merged, "word/document.xml");
    assert!(document.matches("<w:sectPr").count() >= 3);
}

/// Kiểm thủ công trên mẫu thật: CF_MERGE_FILES="a.docx;b.docx" CF_MERGE_OUT=out.docx cargo test -- --ignored
#[test]
#[ignore = "chỉ chạy tay với tệp riêng"]
fn merges_files_from_environment() {
    let files = std::env::var("CF_MERGE_FILES").expect("CF_MERGE_FILES");
    let out = std::env::var("CF_MERGE_OUT").expect("CF_MERGE_OUT");
    let docs: Vec<Vec<u8>> = files
        .split(';')
        .map(|f| std::fs::read(f).unwrap())
        .collect();
    std::fs::write(out, merge_documents(&docs).unwrap()).unwrap();
}

fn doc_with_style(style_id: &str, name: &str, body_text: &str, extra: &str) -> Vec<u8> {
    use std::io::Write;
    let mut out = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
        let options = zip::write::SimpleFileOptions::default();
        let files: [(&str, String); 4] = [
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#.to_owned(),
            ),
            (
                "_rels/.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_owned(),
            ),
            (
                "word/_rels/document.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#.to_owned(),
            ),
            (
                "word/document.xml",
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="{style_id}"/></w:pPr><w:r><w:t>{body_text}</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11907" w:h="16840"/></w:sectPr></w:body></w:document>"#
                ),
            ),
        ];
        for (name, content) in files {
            zip.start_file(name, options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.start_file("word/styles.xml", options).unwrap();
        zip.write_all(
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="{style_id}"><w:name w:val="{name}"/>{extra}</w:style></w:styles>"#
            )
            .as_bytes(),
        )
        .unwrap();
        zip.finish().unwrap();
    }
    out
}

#[test]
fn imported_styles_never_reuse_a_name_of_the_base_document() {
    // Mẫu gốc: style mặc định "Normal" có id Binhthng. Văn bản kèm theo: "Normal" id Normal
    // với giãn dòng khác. Word gộp theo tên nên phải đổi tên, và không được là style mặc định.
    let base = doc_with_style("Binhthng", "Normal", "Hop dong", "<w:pPr/>");
    let attachment = doc_with_style(
        "Normal",
        "Normal",
        "Bien ban",
        r#"<w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr>"#,
    );
    let merged = merge_documents(&[base, attachment]).unwrap();
    let styles = entry(&merged, "word/styles.xml");

    let names: Vec<&str> = styles
        .split("<w:name w:val=\"")
        .skip(1)
        .map(|part| part.split('"').next().unwrap())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_by_key(|name| name.to_lowercase());
    sorted.dedup_by_key(|name| name.to_lowercase());
    assert_eq!(sorted.len(), names.len(), "tên style trùng nhau: {names:?}");
    assert_eq!(styles.matches(r#"w:default="1""#).count(), 1, "{styles}");
    assert!(styles.contains(r#"w:styleId="Binhthng""#));
    assert!(styles.contains(r#"w:styleId="Normal""#));
}
