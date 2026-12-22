use cf_docx::Template;
use cf_testkit::docx::make_docx;

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

#[test]
fn uppercase_minutes_heading_marks_a_merged_contract_template() {
    let body = [
        paragraph("HỢP ĐỒNG"),
        paragraph("Biên bản nghiệm thu Dịch vụ và đưa vào sử dụng;"),
        paragraph("BIÊN BẢN"),
        paragraph("THANH LÝ HỢP ĐỒNG"),
    ]
    .concat();
    let template = Template::compile(&make_docx(&body)).expect("compile");
    assert!(template.contains_minutes());
}

#[test]
fn heading_split_across_runs_is_still_detected() {
    let body = "<w:p><w:r><w:t>BIÊN </w:t></w:r><w:r><w:t>BẢN THANH LÝ</w:t></w:r></w:p>";
    let template = Template::compile(&make_docx(body)).expect("compile");
    assert!(template.contains_minutes());
}

#[test]
fn contract_that_only_mentions_minutes_in_clauses_is_not_merged() {
    let body = [
        paragraph("HỢP ĐỒNG"),
        paragraph("- Biên bản nghiệm thu Dịch vụ và đưa vào sử dụng;"),
        paragraph("Hai Bên ký xác nhận các Biên bản bàn giao trong 05 ngày."),
    ]
    .concat();
    let template = Template::compile(&make_docx(&body)).expect("compile");
    assert!(!template.contains_minutes());
}
