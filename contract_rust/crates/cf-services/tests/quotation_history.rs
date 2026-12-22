use cf_db::{clock::FixedClock, paths::DataPaths, store::Store};
use cf_services::{
    Ctx,
    quotations::history::{self, NewQuotation},
};
use chrono::{NaiveDate, NaiveDateTime};
use rust_decimal::Decimal;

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
fn parse_vnd_reads_grouped_amounts() {
    assert_eq!(
        history::parse_vnd("1.234.000"),
        Some(Decimal::from(1_234_000))
    );
    assert_eq!(
        history::parse_vnd("1.234.000,50"),
        Some(Decimal::from(1_234_000))
    );
    assert_eq!(history::parse_vnd(""), None);
}

#[test]
fn records_list_by_customer_and_link_to_same_customer_contract_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = context(dir.path());
    let contract = ctx.store().contracts[&1].clone();
    let customer_id = contract.customer_id;

    let id = history::record(
        &mut ctx,
        NewQuotation {
            customer_id: Some(customer_id),
            customer_name: "KH".into(),
            kind: history::KIND_CATALOG.into(),
            title: "Gói A".into(),
            total_amount: Some(Decimal::from(5_000_000)),
            quotation_date: NaiveDate::from_ymd_opt(2026, 3, 20),
            file_path: "C:/x/BaoGia.docx".into(),
            file_name: "BaoGia.docx".into(),
        },
    )
    .expect("record");

    let rows = history::for_customer(ctx.store(), customer_id);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_amount, Some(Decimal::from(5_000_000)));
    // Chưa gán: vẫn hiện ở hợp đồng của cùng khách hàng để gán.
    assert_eq!(history::for_contract(ctx.store(), 1).len(), 1);

    history::link_contract(&mut ctx, id, Some(1)).expect("link");
    assert_eq!(ctx.store().quotations[&id].contract_id, Some(1));

    // Hợp đồng của khách hàng khác bị từ chối.
    if let Some(other) = ctx
        .store()
        .contracts
        .values()
        .find(|c| c.customer_id != customer_id)
        .map(|c| c.id)
    {
        assert!(history::link_contract(&mut ctx, id, Some(other)).is_err());
        assert!(history::for_contract(ctx.store(), other).is_empty());
    }

    history::link_contract(&mut ctx, id, None).expect("unlink");
    assert_eq!(ctx.store().quotations[&id].contract_id, None);
    history::delete(&mut ctx, id).expect("delete");
    assert!(history::for_customer(ctx.store(), customer_id).is_empty());
}

#[test]
fn deleting_a_contract_keeps_the_quotation_but_clears_the_link() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = context(dir.path());
    let customer_id = ctx.store().contracts[&1].customer_id;
    let id = history::record(
        &mut ctx,
        NewQuotation {
            customer_id: Some(customer_id),
            kind: history::KIND_MANUAL.into(),
            ..NewQuotation::default()
        },
    )
    .expect("record");
    history::link_contract(&mut ctx, id, Some(1)).expect("link");
    ctx.store_mut()
        .conn
        .execute("DELETE FROM contract_events WHERE contract_id = 1", [])
        .expect("events");
    ctx.store_mut()
        .conn
        .execute("DELETE FROM contract_items WHERE contract_id = 1", [])
        .expect("items");
    ctx.store_mut()
        .conn
        .execute("DELETE FROM contracts WHERE id = 1", [])
        .expect("delete contract");
    ctx.store_mut().reload().expect("reload");
    assert_eq!(ctx.store().quotations[&id].contract_id, None);
    assert_eq!(ctx.store().quotations[&id].title, "Báo giá tự nhập");
}
