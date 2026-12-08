//! Mẫu Word cho báo giá tự nhập, nằm trong thư mục dữ liệu để người dùng tự sửa.
//!
//! Người dùng sửa file `.docx` thoải mái miễn giữ nguyên các placeholder. Thiếu file thì dùng
//! bản đi kèm; xóa file thì lần mở sau được cài lại bản mặc định.

use std::path::{Path, PathBuf};

use cf_db::paths::DataPaths;

use crate::ServiceError;

/// Tên file mẫu của từng bố cục báo giá tự nhập.
pub const LAYOUT_FILES: [&str; 5] = [
    "sample_quote_compact.docx",
    "sample_quote_formal.docx",
    "sample_quote_landscape.docx",
    "sample_quote_features.docx",
    "sample_quote_terms.docx",
];

pub fn layouts_dir(paths: &DataPaths) -> PathBuf {
    paths.root.join("quote_layouts")
}

/// Chép các mẫu mặc định còn thiếu vào thư mục; không đụng file đã có. Trả về số file mới chép.
pub fn ensure_layout_files(dir: &Path) -> Result<usize, ServiceError> {
    std::fs::create_dir_all(dir)?;
    let mut copied = 0;
    for name in LAYOUT_FILES {
        let target = dir.join(name);
        if target.exists() {
            continue;
        }
        let bytes = crate::assets::default_template_bytes(name)
            .ok_or_else(|| ServiceError::NotFound(format!("Không có mẫu mặc định {name}.")))?;
        std::fs::write(&target, bytes)?;
        copied += 1;
    }
    Ok(copied)
}

/// Mẫu đang dùng của bố cục: file trong thư mục dữ liệu nếu có, không thì bản mặc định.
/// File người dùng sửa hỏng (không mở được hoặc không phải DOCX hợp lệ) bị từ chối kèm tên file,
/// để không âm thầm sinh ra báo giá sai.
pub fn layout_template_bytes(dir: &Path, filename: &str) -> Result<Vec<u8>, ServiceError> {
    if !LAYOUT_FILES.contains(&filename) {
        return Err(ServiceError::Invalid("Mẫu báo giá không hợp lệ.".into()));
    }
    let custom = dir.join(filename);
    if custom.is_file() {
        let bytes = std::fs::read(&custom)?;
        cf_docx::Template::compile(&bytes).map_err(|error| {
            ServiceError::Invalid(format!(
                "File mẫu {} bị lỗi: {error}. Hãy sửa lại hoặc xóa file để dùng mẫu mặc định.",
                custom.display()
            ))
        })?;
        return Ok(bytes);
    }
    crate::assets::default_template_bytes(filename)
        .ok_or_else(|| ServiceError::NotFound(format!("Không có mẫu mặc định {filename}.")))
}
