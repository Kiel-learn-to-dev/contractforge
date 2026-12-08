//! Ghép nhiều tệp DOCX đã render thành một tệp: mỗi tệp thành một section riêng
//! (giữ nguyên lề, header/footer của chính nó), bắt đầu ở trang mới.
//!
//! Tệp đầu là gói gốc. Với mỗi tệp sau, hàm này:
//! - gộp style (style trùng id nhưng khác nội dung được đổi tên),
//! - dời `numId`/`abstractNumId` để danh sách đánh số không lẫn nhau,
//! - chép header/footer/ảnh/liên kết mà thân tài liệu tham chiếu (đổi tên, cấp `rId` mới),
//! - bổ sung khai báo namespace còn thiếu ở thẻ gốc.
//!
//! Không hỗ trợ chú thích cuối trang/cuối văn bản (`footnoteReference`); gặp thì báo lỗi.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
};

use regex::{Captures, Regex};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::DocxError;

const DOCUMENT: &str = "word/document.xml";
const STYLES: &str = "word/styles.xml";
const NUMBERING: &str = "word/numbering.xml";
const DOC_RELS: &str = "word/_rels/document.xml.rels";
const CONTENT_TYPES: &str = "[Content_Types].xml";

type Parts = Vec<(String, Vec<u8>)>;

fn invalid(message: impl Into<String>) -> DocxError {
    DocxError::Xml(message.into())
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("regex hằng số hợp lệ")
}

fn read_parts(bytes: &[u8]) -> Result<Parts, DocxError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut parts = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|error| DocxError::Open(error.to_string()))?
            .into_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        parts.push((name, data));
    }
    Ok(parts)
}

fn find<'a>(parts: &'a Parts, name: &str) -> Option<&'a [u8]> {
    parts
        .iter()
        .find(|(part, _)| part == name)
        .map(|(_, data)| data.as_slice())
}

fn find_text(parts: &Parts, name: &str) -> Result<Option<String>, DocxError> {
    find(parts, name)
        .map(|data| {
            String::from_utf8(data.to_vec())
                .map_err(|_| invalid(format!("{name} không phải UTF-8")))
        })
        .transpose()
}

fn require_text(parts: &Parts, name: &str) -> Result<String, DocxError> {
    find_text(parts, name)?.ok_or_else(|| invalid(format!("Thiếu phần {name} trong tệp DOCX.")))
}

fn set_text(parts: &mut Parts, name: &str, text: String) {
    if let Some((_, data)) = parts.iter_mut().find(|(part, _)| part == name) {
        *data = text.into_bytes();
    } else {
        parts.push((name.to_owned(), text.into_bytes()));
    }
}

/// Tách `<w:document ...>` (thẻ mở gốc) / phần trong `<w:body>` / phần đuôi.
struct Document {
    prefix: String, // từ đầu tệp đến hết `<w:body>`
    inner: String,  // nội dung trong body
    suffix: String, // từ `</w:body>` đến hết
}

fn split_document(xml: &str) -> Result<Document, DocxError> {
    let body_open = xml
        .find("<w:body>")
        .ok_or_else(|| invalid("Không tìm thấy <w:body>."))?
        + "<w:body>".len();
    let body_close = xml
        .rfind("</w:body>")
        .ok_or_else(|| invalid("Không tìm thấy </w:body>."))?;
    Ok(Document {
        prefix: xml[..body_open].to_owned(),
        inner: xml[body_open..body_close].to_owned(),
        suffix: xml[body_close..].to_owned(),
    })
}

/// Tách thân thành (nội dung, sectPr cuối).
fn split_final_section(inner: &str) -> Result<(String, String), DocxError> {
    let trimmed = inner.trim_end();
    if !trimmed.ends_with("</w:sectPr>") {
        return Err(invalid("Thân tài liệu không kết thúc bằng <w:sectPr>."));
    }
    let start = trimmed
        .rfind("<w:sectPr")
        .ok_or_else(|| invalid("Không tìm thấy <w:sectPr>."))?;
    Ok((trimmed[..start].to_owned(), trimmed[start..].to_owned()))
}

fn root_open_tag(prefix: &str) -> Result<(usize, usize), DocxError> {
    let found = regex(r"<w:document\b[^>]*>")
        .find(prefix)
        .ok_or_else(|| invalid("Không tìm thấy thẻ gốc <w:document>."))?;
    Ok((found.start(), found.end()))
}

/// Thêm namespace còn thiếu và gộp `mc:Ignorable` của `other` vào thẻ gốc của `base`.
fn merge_namespaces(base_prefix: &mut String, other_prefix: &str) -> Result<(), DocxError> {
    let (b_start, b_end) = root_open_tag(base_prefix)?;
    let (o_start, o_end) = root_open_tag(other_prefix)?;
    let mut root = base_prefix[b_start..b_end].to_owned();
    let other = &other_prefix[o_start..o_end];
    let ns = regex(r#"xmlns:([A-Za-z0-9_]+)="([^"]*)""#);
    let existing: BTreeMap<String, String> = ns
        .captures_iter(&root)
        .map(|c| (c[1].to_owned(), c[2].to_owned()))
        .collect();
    let mut additions = String::new();
    for c in ns.captures_iter(other) {
        match existing.get(&c[1]) {
            Some(uri) if uri != &c[2] => {
                return Err(invalid(format!(
                    "Namespace '{}' khai báo khác nhau giữa các tệp.",
                    &c[1]
                )));
            }
            Some(_) => {}
            None => additions.push_str(&format!(r#" xmlns:{}="{}""#, &c[1], &c[2])),
        }
    }
    if !additions.is_empty() {
        let at = root.len() - 1;
        root.insert_str(at, &additions);
    }
    let ignorable = regex(r#"mc:Ignorable="([^"]*)""#);
    let other_tokens: Vec<String> = ignorable
        .captures(other)
        .map(|c| c[1].split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    if !other_tokens.is_empty() {
        let mut tokens: Vec<String> = ignorable
            .captures(&root)
            .map(|c| c[1].split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        for token in other_tokens {
            if !tokens.contains(&token) {
                tokens.push(token);
            }
        }
        let joined = tokens.join(" ");
        if ignorable.is_match(&root) {
            root = ignorable
                .replace(&root, format!(r#"mc:Ignorable="{joined}""#).as_str())
                .into_owned();
        } else {
            let at = root.len() - 1;
            root.insert_str(at, &format!(r#" mc:Ignorable="{joined}""#));
        }
    }
    base_prefix.replace_range(b_start..b_end, &root);
    Ok(())
}

fn style_re() -> Regex {
    regex(r#"(?s)<w:style\b[^>]*?w:styleId="([^"]+)"[^>]*>.*?</w:style>"#)
}

fn offset_num_ids(text: &str, offset: u32) -> String {
    regex(r#"<w:numId w:val="(\d+)""#)
        .replace_all(text, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            let shifted = if n == 0 { 0 } else { n + offset };
            format!(r#"<w:numId w:val="{shifted}""#)
        })
        .into_owned()
}

fn rename_style_refs(text: &str, renames: &BTreeMap<String, String>) -> String {
    if renames.is_empty() {
        return text.to_owned();
    }
    regex(r#"<w:(pStyle|rStyle|tblStyle|basedOn|next|link) w:val="([^"]+)""#)
        .replace_all(text, |c: &Captures| {
            let value = renames.get(&c[2]).map_or(&c[2], String::as_str);
            format!(r#"<w:{} w:val="{value}""#, &c[1])
        })
        .into_owned()
}

/// Gộp style của `other` vào `base`; trả về bảng đổi tên style xung đột.
fn merge_styles(
    base: &mut String,
    other: &str,
    tag: &str,
    num_offset: u32,
) -> BTreeMap<String, String> {
    let re = style_re();
    let existing: BTreeMap<String, String> = re
        .captures_iter(base)
        .map(|c| (c[1].to_owned(), c[0].to_owned()))
        .collect();
    let mut renames = BTreeMap::new();
    for c in re.captures_iter(other) {
        if existing.get(&c[1]).is_some_and(|text| text != &c[0]) {
            renames.insert(c[1].to_owned(), format!("{}_{tag}", &c[1]));
        }
    }
    // Word nhận style theo TÊN (w:name), không theo styleId: hai style cùng tên bị coi là một
    // và định nghĩa nhập sau đè lên style gốc (giãn dòng, before/after, số thứ tự của biên bản
    // kèm theo lan sang hợp đồng). Vì vậy style nhập vào phải có tên chưa dùng, và không được
    // giữ cờ mặc định.
    let name_re = regex(r#"<w:name w:val="([^"]*)""#);
    let mut used_names: BTreeSet<String> = re
        .find_iter(base)
        .filter_map(|m| name_re.captures(m.as_str()).map(|c| c[1].to_lowercase()))
        .collect();
    let mut appended = String::new();
    for c in re.captures_iter(other) {
        let id = &c[1];
        if existing.get(id).is_some_and(|text| text == &c[0]) {
            continue;
        }
        let mut text = rename_style_refs(&c[0], &renames);
        if let Some(new_id) = renames.get(id) {
            text = text.replacen(
                &format!(r#"w:styleId="{id}""#),
                &format!(r#"w:styleId="{new_id}""#),
                1,
            );
        }
        if let Some(name) = name_re.captures(&text).map(|n| n[1].to_owned()) {
            let mut unique = name.clone();
            let mut attempt = 0;
            while used_names.contains(&unique.to_lowercase()) {
                attempt += 1;
                unique = if attempt == 1 {
                    format!("{name} ({tag})")
                } else {
                    format!("{name} ({tag}-{attempt})")
                };
            }
            if unique != name {
                text = text.replacen(
                    &format!(r#"<w:name w:val="{name}""#),
                    &format!(r#"<w:name w:val="{unique}""#),
                    1,
                );
                text = text.replacen(r#" w:default="1""#, "", 1);
            }
            used_names.insert(unique.to_lowercase());
        }
        appended.push_str(&offset_num_ids(&text, num_offset));
    }
    if !appended.is_empty()
        && let Some(at) = base.rfind("</w:styles>")
    {
        base.insert_str(at, &appended);
    }
    renames
}

fn max_of(pattern: &str, text: &str) -> Option<u32> {
    regex(pattern)
        .captures_iter(text)
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max()
}

/// Gộp numbering; trả về độ dời `numId` đã áp cho `other`.
fn merge_numbering(base: &mut String, other: &str) -> u32 {
    let abstract_re = regex(r"(?s)<w:abstractNum\b[^>]*>.*?</w:abstractNum>");
    let num_re = regex(r"(?s)<w:num\b[^>]*>.*?</w:num>");
    let abstract_offset =
        max_of(r#"<w:abstractNum\b[^>]*w:abstractNumId="(\d+)""#, base).map_or(0, |n| n + 1);
    let num_offset = max_of(r#"<w:num\b[^>]*w:numId="(\d+)""#, base).map_or(0, |n| n + 1);
    let strip = regex(r#"<w:(nsid|tmpl) w:val="[^"]*"/>"#);
    let abstract_id = regex(r#"w:abstractNumId="(\d+)""#);
    let mut abstracts = String::new();
    for m in abstract_re.find_iter(other) {
        let text = strip.replace_all(m.as_str(), "");
        let text = abstract_id.replace(&text, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            format!(r#"w:abstractNumId="{}""#, n + abstract_offset)
        });
        abstracts.push_str(&text);
    }
    let nums_id = regex(r#"w:numId="(\d+)""#);
    let nums_abstract = regex(r#"<w:abstractNumId w:val="(\d+)""#);
    let mut nums = String::new();
    for m in num_re.find_iter(other) {
        let text = nums_id.replace(m.as_str(), |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            format!(r#"w:numId="{}""#, n + num_offset)
        });
        let text = nums_abstract.replace_all(&text, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            format!(r#"<w:abstractNumId w:val="{}""#, n + abstract_offset)
        });
        nums.push_str(&text);
    }
    let nums_at = base
        .find("<w:numIdMacAtCleanup")
        .or_else(|| base.rfind("</w:numbering>"));
    if let Some(at) = nums_at {
        base.insert_str(at, &nums);
    }
    let abstracts_at = num_re
        .find(base)
        .map(|m| m.start())
        .or_else(|| base.rfind("</w:numbering>"));
    if let Some(at) = abstracts_at {
        base.insert_str(at, &abstracts);
    }
    num_offset
}

fn normalize_path(dir: &str, target: &str) -> String {
    let joined = if let Some(stripped) = target.strip_prefix('/') {
        stripped.to_owned()
    } else if dir.is_empty() {
        target.to_owned()
    } else {
        format!("{dir}/{target}")
    };
    let mut out: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out.join("/")
}

fn relative_path(from_dir: &str, to: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|p| !p.is_empty()).collect();
    let target: Vec<&str> = to.split('/').collect();
    let mut common = 0;
    while common < from.len() && common + 1 < target.len() && from[common] == target[common] {
        common += 1;
    }
    let mut out: Vec<String> = vec!["..".to_owned(); from.len() - common];
    out.extend(target[common..].iter().map(|p| (*p).to_owned()));
    out.join("/")
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn suffixed(path: &str, tag: &str) -> String {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let renamed = match file.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}_{tag}.{ext}"),
        None => format!("{file}_{tag}"),
    };
    if dir.is_empty() {
        renamed
    } else {
        format!("{dir}/{renamed}")
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    regex(&format!(r#"\b{name}="([^"]*)""#))
        .captures(tag)
        .map(|c| c[1].to_owned())
}

/// Chép một phần (kèm quan hệ con của nó) từ tệp nguồn sang gói đích.
struct Importer<'a> {
    source: &'a Parts,
    source_types: String,
    tag: &'a str,
    imported: BTreeMap<String, String>,
    added: Parts,
    new_overrides: Vec<(String, String)>, // (partName mới, contentType)
    new_defaults: BTreeMap<String, String>, // phần mở rộng -> contentType
}

impl Importer<'_> {
    fn content_type_of(&self, old: &str) -> Option<(bool, String)> {
        let by_override = regex(r#"<Override\b[^>]*/>"#)
            .find_iter(&self.source_types)
            .map(|m| m.as_str())
            .find(|tag| attr(tag, "PartName").as_deref() == Some(&format!("/{old}")))
            .and_then(|tag| attr(tag, "ContentType"));
        if let Some(content_type) = by_override {
            return Some((true, content_type));
        }
        let ext = old.rsplit_once('.')?.1.to_ascii_lowercase();
        regex(r#"<Default\b[^>]*/>"#)
            .find_iter(&self.source_types)
            .map(|m| m.as_str())
            .find(|tag| {
                attr(tag, "Extension").is_some_and(|value| value.eq_ignore_ascii_case(&ext))
            })
            .and_then(|tag| attr(tag, "ContentType"))
            .map(|content_type| (false, content_type))
    }

    fn import(&mut self, old: &str) -> Result<String, DocxError> {
        if let Some(done) = self.imported.get(old) {
            return Ok(done.clone());
        }
        let data = find(self.source, old)
            .ok_or_else(|| invalid(format!("Quan hệ trỏ tới phần không tồn tại: {old}")))?
            .to_vec();
        let new = suffixed(old, self.tag);
        self.imported.insert(old.to_owned(), new.clone());
        if let Some((is_override, content_type)) = self.content_type_of(old) {
            if is_override {
                self.new_overrides.push((new.clone(), content_type));
            } else if let Some((_, ext)) = new.rsplit_once('.') {
                self.new_defaults
                    .insert(ext.to_ascii_lowercase(), content_type);
            }
        }
        self.added.push((new.clone(), data));
        let old_rels = format!(
            "{}/_rels/{}.rels",
            dir_of(old),
            old.rsplit('/').next().unwrap_or(old)
        );
        if let Some(rels_text) = find_text(self.source, &old_rels)? {
            let new_rels = format!(
                "{}/_rels/{}.rels",
                dir_of(&new),
                new.rsplit('/').next().unwrap_or(&new)
            );
            let mut rewritten = rels_text.clone();
            for m in regex(r#"<Relationship\b[^>]*/>"#).find_iter(&rels_text) {
                let tag = m.as_str();
                if attr(tag, "TargetMode").as_deref() == Some("External") {
                    continue;
                }
                let Some(target) = attr(tag, "Target") else {
                    continue;
                };
                let child_old = normalize_path(dir_of(old), &target);
                let child_new = self.import(&child_old)?;
                let new_target = relative_path(dir_of(&new), &child_new);
                let new_tag = tag.replacen(
                    &format!(r#"Target="{target}""#),
                    &format!(r#"Target="{new_target}""#),
                    1,
                );
                rewritten = rewritten.replacen(tag, &new_tag, 1);
            }
            self.added.push((new_rels, rewritten.into_bytes()));
        }
        Ok(new)
    }
}

/// Ghép các tệp DOCX theo thứ tự; mỗi tệp bắt đầu ở trang mới với section riêng.
pub fn merge_documents(docs: &[Vec<u8>]) -> Result<Vec<u8>, DocxError> {
    match docs {
        [] => return Err(DocxError::Open("Không có tài liệu để ghép.".into())),
        [only] => return Ok(only.clone()),
        _ => {}
    }
    let mut parts = read_parts(&docs[0])?;
    let mut document = split_document(&require_text(&parts, DOCUMENT)?)?;
    let (mut content, first_section) = split_final_section(&document.inner)?;
    let mut last_section = first_section;
    let mut styles = find_text(&parts, STYLES)?;
    let mut numbering = find_text(&parts, NUMBERING)?;
    let mut rels = require_text(&parts, DOC_RELS)?;
    let mut types = require_text(&parts, CONTENT_TYPES)?;
    let mut new_parts: Parts = Vec::new();

    for (index, bytes) in docs.iter().enumerate().skip(1) {
        let tag = format!("m{index}");
        let source = read_parts(bytes)?;
        let other = split_document(&require_text(&source, DOCUMENT)?)?;
        if other.inner.contains("<w:footnoteReference")
            || other.inner.contains("<w:endnoteReference")
        {
            return Err(invalid(
                "Chưa hỗ trợ ghép tệp có chú thích cuối trang/văn bản.",
            ));
        }
        merge_namespaces(&mut document.prefix, &other.prefix)?;
        let (mut body, section) = split_final_section(&other.inner)?;
        let mut section = section;

        // Danh sách đánh số.
        let mut num_offset = 0;
        if let (Some(base_numbering), Some(other_numbering)) =
            (numbering.as_mut(), find_text(&source, NUMBERING)?)
        {
            num_offset = merge_numbering(base_numbering, &other_numbering);
        }
        // Style.
        let mut renames = BTreeMap::new();
        if let (Some(base_styles), Some(other_styles)) =
            (styles.as_mut(), find_text(&source, STYLES)?)
        {
            renames = merge_styles(base_styles, &other_styles, &tag, num_offset);
        }
        // Quan hệ (header/footer/ảnh/liên kết) mà thân tham chiếu.
        let source_types = require_text(&source, CONTENT_TYPES)?;
        let source_rels = find_text(&source, DOC_RELS)?.unwrap_or_default();
        let referenced: BTreeSet<String> = regex(r#"\br:(?:id|embed|link)="([^"]+)""#)
            .captures_iter(&format!("{body}{section}"))
            .map(|c| c[1].to_owned())
            .collect();
        let mut importer = Importer {
            source: &source,
            source_types,
            tag: &tag,
            imported: BTreeMap::new(),
            added: Vec::new(),
            new_overrides: Vec::new(),
            new_defaults: BTreeMap::new(),
        };
        let mut id_map: BTreeMap<String, String> = BTreeMap::new();
        let mut rel_additions = String::new();
        for rel_tag in regex(r#"<Relationship\b[^>]*/>"#)
            .find_iter(&source_rels)
            .map(|m| m.as_str())
        {
            let Some(old_id) = attr(rel_tag, "Id") else {
                continue;
            };
            if !referenced.contains(&old_id) {
                continue;
            }
            let new_id = format!("{tag}{old_id}");
            let kind = attr(rel_tag, "Type").unwrap_or_default();
            let target = attr(rel_tag, "Target").unwrap_or_default();
            if attr(rel_tag, "TargetMode").as_deref() == Some("External") {
                rel_additions.push_str(&format!(
                    r#"<Relationship Id="{new_id}" Type="{kind}" Target="{target}" TargetMode="External"/>"#
                ));
            } else {
                let old_path = normalize_path("word", &target);
                let new_path = importer.import(&old_path)?;
                let new_target = relative_path("word", &new_path);
                rel_additions.push_str(&format!(
                    r#"<Relationship Id="{new_id}" Type="{kind}" Target="{new_target}"/>"#
                ));
            }
            id_map.insert(old_id, new_id);
        }
        for id in &referenced {
            if !id_map.contains_key(id) {
                return Err(invalid(format!(
                    "Thân tài liệu tham chiếu rId không có quan hệ: {id}"
                )));
            }
        }
        if let Some(at) = rels.rfind("</Relationships>") {
            rels.insert_str(at, &rel_additions);
        }
        let mut type_additions = String::new();
        for (name, content_type) in &importer.new_overrides {
            type_additions.push_str(&format!(
                r#"<Override PartName="/{name}" ContentType="{content_type}"/>"#
            ));
        }
        for (ext, content_type) in &importer.new_defaults {
            let has = regex(r#"<Default\b[^>]*/>"#).find_iter(&types).any(|m| {
                attr(m.as_str(), "Extension").is_some_and(|v| v.eq_ignore_ascii_case(ext))
            });
            if !has {
                type_additions.push_str(&format!(
                    r#"<Default Extension="{ext}" ContentType="{content_type}"/>"#
                ));
            }
        }
        if let Some(at) = types.rfind("</Types>") {
            types.insert_str(at, &type_additions);
        }
        new_parts.extend(importer.added);

        // Viết lại tham chiếu trong thân của tệp này.
        for text in [&mut body, &mut section] {
            let mut current = offset_num_ids(text, num_offset);
            current = rename_style_refs(&current, &renames);
            current = regex(r#"\br:(id|embed|link)="([^"]+)""#)
                .replace_all(&current, |c: &Captures| {
                    format!(
                        r#"r:{}="{}""#,
                        &c[1],
                        id_map.get(&c[2]).map_or(&c[2], String::as_str)
                    )
                })
                .into_owned();
            current = regex(r#" w14:(?:paraId|textId)="[^"]*""#)
                .replace_all(&current, "")
                .into_owned();
            let bookmark_shift = 1000 * u32::try_from(index).unwrap_or(1);
            current = regex(r#"(<w:bookmark(?:Start|End)\b[^>]*?\bw:id=")(\d+)""#)
                .replace_all(&current, |c: &Captures| {
                    let n: u32 = c[2].parse().unwrap_or(0);
                    format!(r#"{}{}""#, &c[1], n + bookmark_shift)
                })
                .into_owned();
            *text = current;
        }

        // Kết thúc section trước bằng đoạn mang sectPr rồi nối nội dung mới.
        content.push_str(&format!("<w:p><w:pPr>{last_section}</w:pPr></w:p>"));
        content.push_str(&body);
        last_section = section;
    }

    document.inner = format!("{content}{last_section}");
    let document_xml = format!("{}{}{}", document.prefix, document.inner, document.suffix);
    set_text(&mut parts, DOCUMENT, document_xml);
    if let Some(text) = styles {
        set_text(&mut parts, STYLES, text);
    }
    if let Some(text) = numbering {
        set_text(&mut parts, NUMBERING, text);
    }
    set_text(&mut parts, DOC_RELS, rels);
    set_text(&mut parts, CONTENT_TYPES, types);
    let existing: BTreeSet<String> = parts.iter().map(|(name, _)| name.clone()).collect();
    for (name, data) in new_parts {
        if !existing.contains(&name) {
            parts.push((name, data));
        }
    }

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in &parts {
        writer
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .map_err(|error| DocxError::Open(error.to_string()))?;
        writer.write_all(data)?;
    }
    let cursor = writer
        .finish()
        .map_err(|error| DocxError::Open(error.to_string()))?;
    Ok(cursor.into_inner())
}
