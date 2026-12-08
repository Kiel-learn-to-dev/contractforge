//! Lịch sử báo giá: mỗi lần lưu file báo giá thành công ghi một dòng, để biết khách hàng
//! nào đã được báo giá ngày nào và gán báo giá vào hợp đồng.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use cf_db::{
    change::{Change, ChangeValue},
    codec,
    model::QuotationRecord,
    store::Store,
};
use rusqlite::types::Value;
use rust_decimal::Decimal;

use crate::{Ctx, ServiceError};

/// Loại báo giá theo ba tab của màn Báo giá.
pub const KIND_CATALOG: &str = "catalog";
pub const KIND_MANUAL: &str = "manual";
pub const KIND_REQUEST: &str = "request";

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        KIND_CATALOG => "Báo giá theo gói",
        KIND_MANUAL => "Báo giá tự nhập",
        KIND_REQUEST => "Yêu cầu báo giá",
        _ => "Báo giá",
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewQuotation {
    pub customer_id: Option<i64>,
    pub customer_name: String,
    pub kind: String,
    pub title: String,
    pub total_amount: Option<Decimal>,
    pub quotation_date: Option<NaiveDate>,
    pub file_path: String,
    pub file_name: String,
}

/// Đọc số tiền đã định dạng kiểu "1.234.000" (VNĐ, không phần lẻ).
pub fn parse_vnd(text: &str) -> Option<Decimal> {
    let digits = text
        .split([',', ' '])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>();
    (!digits.is_empty()).then(|| digits.parse().ok()).flatten()
}

fn text(value: &str) -> ChangeValue {
    let value = value.trim();
    ChangeValue::Sql(if value.is_empty() {
        Value::Null
    } else {
        Value::Text(value.to_owned())
    })
}

/// Ghi một báo giá vừa lưu. Khách hàng không còn tồn tại thì chỉ giữ tên.
pub fn record(ctx: &mut Ctx, input: NewQuotation) -> Result<i64, ServiceError> {
    let customer_id = input
        .customer_id
        .filter(|id| ctx.store().customers.contains_key(id));
    let title = if input.title.trim().is_empty() {
        kind_label(&input.kind).to_owned()
    } else {
        input.title.trim().to_owned()
    };
    let now = ctx.clock().now_utc();
    let values = BTreeMap::from([
        (
            "customer_id".into(),
            ChangeValue::Sql(customer_id.map_or(Value::Null, Value::Integer)),
        ),
        ("kind".into(), ChangeValue::Sql(Value::Text(input.kind))),
        ("title".into(), ChangeValue::Sql(Value::Text(title))),
        ("customer_name".into(), text(&input.customer_name)),
        (
            "total_amount".into(),
            ChangeValue::Sql(codec::write_decimal(input.total_amount)),
        ),
        (
            "quotation_date".into(),
            ChangeValue::Sql(codec::write_date(input.quotation_date)),
        ),
        ("file_path".into(), text(&input.file_path)),
        ("file_name".into(), text(&input.file_name)),
        (
            "created_at".into(),
            ChangeValue::Sql(codec::write_datetime(Some(now))),
        ),
    ]);
    let result = ctx
        .store_mut()
        .apply(vec![Change::insert("quotations", values)])?;
    result
        .inserted_ids
        .first()
        .copied()
        .ok_or_else(|| ServiceError::Invalid("Không ghi được lịch sử báo giá.".into()))
}

/// Gán (hoặc bỏ gán khi `contract_id` là None) báo giá vào hợp đồng của cùng khách hàng.
pub fn link_contract(
    ctx: &mut Ctx,
    quotation_id: i64,
    contract_id: Option<i64>,
) -> Result<(), ServiceError> {
    let store = ctx.store();
    let quotation = store
        .quotations
        .get(&quotation_id)
        .ok_or_else(|| ServiceError::NotFound("Không tìm thấy báo giá.".into()))?;
    if let Some(contract_id) = contract_id {
        let contract = store
            .contracts
            .get(&contract_id)
            .ok_or_else(|| ServiceError::NotFound("Không tìm thấy hợp đồng.".into()))?;
        if quotation
            .customer_id
            .is_some_and(|customer| customer != contract.customer_id)
        {
            return Err(ServiceError::Invalid(
                "Báo giá thuộc khách hàng khác, không gán được vào hợp đồng này.".into(),
            ));
        }
    }
    let fields = BTreeMap::from([(
        "contract_id".into(),
        ChangeValue::Sql(contract_id.map_or(Value::Null, Value::Integer)),
    )]);
    ctx.store_mut()
        .apply(vec![Change::update("quotations", quotation_id, fields)])?;
    Ok(())
}

/// Xóa dòng lịch sử (không đụng tới file người dùng đã lưu).
pub fn delete(ctx: &mut Ctx, quotation_id: i64) -> Result<(), ServiceError> {
    if !ctx.store().quotations.contains_key(&quotation_id) {
        return Err(ServiceError::NotFound("Không tìm thấy báo giá.".into()));
    }
    ctx.store_mut()
        .apply(vec![Change::delete("quotations", quotation_id)])?;
    Ok(())
}

fn newest_first(mut rows: Vec<QuotationRecord>) -> Vec<QuotationRecord> {
    rows.sort_by(|a, b| {
        b.quotation_date
            .cmp(&a.quotation_date)
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.id.cmp(&a.id))
    });
    rows
}

/// Báo giá của một khách hàng, mới nhất trước.
pub fn for_customer(store: &Store, customer_id: i64) -> Vec<QuotationRecord> {
    newest_first(
        store
            .quotations
            .values()
            .filter(|q| q.customer_id == Some(customer_id))
            .cloned()
            .collect(),
    )
}

/// Báo giá hiển thị ở một hợp đồng: đã gán vào hợp đồng này, cộng các báo giá chưa gán của
/// cùng khách hàng (để gán). Báo giá đã gán hợp đồng khác không hiện.
pub fn for_contract(store: &Store, contract_id: i64) -> Vec<QuotationRecord> {
    let Some(contract) = store.contracts.get(&contract_id) else {
        return Vec::new();
    };
    newest_first(
        store
            .quotations
            .values()
            .filter(|q| {
                q.contract_id == Some(contract_id)
                    || (q.contract_id.is_none() && q.customer_id == Some(contract.customer_id))
            })
            .cloned()
            .collect(),
    )
}
