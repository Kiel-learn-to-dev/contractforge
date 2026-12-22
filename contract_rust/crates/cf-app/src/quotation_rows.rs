//! Chuyển lịch sử báo giá sang dòng hiển thị cho chi tiết khách hàng / hợp đồng.

use std::path::Path;

use cf_db::{model::QuotationRecord, store::Store};
use cf_services::quotations::history;

use crate::{QuotationRowData, view};

/// `here` là hợp đồng đang xem (chi tiết HĐ); None khi xem từ khách hàng.
pub fn rows(
    store: &Store,
    records: Vec<QuotationRecord>,
    here: Option<i64>,
) -> Vec<QuotationRowData> {
    records
        .into_iter()
        .map(|q| {
            let link_label = match q.contract_id {
                Some(id) if Some(id) == here => "Đã gán vào hợp đồng này".to_owned(),
                Some(id) => store
                    .contracts
                    .get(&id)
                    .map(|c| format!("Đã gán HĐ {}", c.contract_number))
                    .unwrap_or_default(),
                None => "Chưa gán hợp đồng".to_owned(),
            };
            let path = q.file_path.clone().unwrap_or_default();
            let date = q.quotation_date.map_or_else(
                || q.created_at.format("%d/%m/%Y").to_string(),
                |d| d.format("%d/%m/%Y").to_string(),
            );
            QuotationRowData {
                id: i32::try_from(q.id).unwrap_or_default(),
                date: date.into(),
                kind: history::kind_label(&q.kind).into(),
                title: q.title.clone().into(),
                total: q
                    .total_amount
                    .map(|amount| view::money_text(Some(amount)))
                    .unwrap_or_default()
                    .into(),
                file_name: q.file_name.clone().unwrap_or_default().into(),
                has_file: !path.is_empty() && Path::new(&path).is_file(),
                file_path: path.into(),
                linked_here: here.is_some() && q.contract_id == here,
                link_label: link_label.into(),
            }
        })
        .collect()
}
