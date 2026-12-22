use std::collections::{BTreeMap, BTreeSet};

use cf_core::{lifecycle::ACTIVE_LIFECYCLE, template_rules::normalize_group};
use cf_db::{model::Product, store::Store};
use rust_decimal::Decimal;

#[derive(Debug, Clone, PartialEq)]
pub struct ProductBreakdown {
    pub name: String,
    pub code: String,
    pub count: usize,
    pub total_value: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecentActivity {
    pub event_id: i64,
    pub contract_id: i64,
    pub contract_number: String,
    pub customer_name: String,
    pub event_type: String,
    pub description: String,
    pub occurred_at: chrono::NaiveDateTime,
}

/// Sản phẩm đứng đầu chuỗi thay thế (`replaced_by_id`), dừng khi gặp vòng lặp.
fn chain_head<'a>(store: &'a Store, product: &'a Product) -> &'a Product {
    let mut current = product;
    let mut seen = BTreeSet::from([current.id]);
    while let Some(next) = current
        .replaced_by_id
        .and_then(|id| store.products.get(&id))
        .filter(|next| seen.insert(next.id))
    {
        current = next;
    }
    current
}

/// Khóa họ sản phẩm: mã nhóm (`group_code`), nếu trống thì sản phẩm đầu chuỗi thay thế.
fn family_key(store: &Store, product: &Product) -> String {
    match normalize_group(product.group_code.as_deref()) {
        Some(group) => format!("g:{group}"),
        None => format!("p:{}", chain_head(store, product).id),
    }
}

/// Tên hiển thị của một họ: sản phẩm đang dùng (đầu chuỗi, ưu tiên còn hoạt động).
fn family_label<'a>(store: &'a Store, key: &str, members: &[&'a Product]) -> &'a Product {
    let heads = members
        .iter()
        .map(|product| chain_head(store, product))
        .filter(|head| family_key(store, head) == key)
        .collect::<Vec<_>>();
    let pool = if heads.is_empty() {
        members.to_vec()
    } else {
        heads
    };
    pool.iter()
        .copied()
        .max_by_key(|product| (product.is_active, product.id))
        .unwrap_or(members[0])
}

/// Cơ cấu HĐ đang trong vòng đời hiệu lực theo họ sản phẩm. Gói cũ đã được thay bằng gói mới
/// (cùng mã nhóm hoặc nối bằng `replaced_by_id`) được gộp vào một lát, mang tên gói mới.
pub fn contracts_by_product(store: &Store) -> Vec<ProductBreakdown> {
    let mut groups = BTreeMap::<String, (Vec<&Product>, usize, Decimal)>::new();
    for contract in store.contracts.values().filter(|contract| {
        ACTIVE_LIFECYCLE
            .iter()
            .any(|status| status == &contract.status)
    }) {
        let (key, product) = match contract.product_id {
            None => ("-".to_owned(), None),
            Some(id) => match store.products.get(&id) {
                Some(product) => (family_key(store, product), Some(product)),
                None => continue,
            },
        };
        let (members, count, amount) = groups.entry(key).or_default();
        if let Some(product) = product
            && !members.iter().any(|member| member.id == product.id)
        {
            members.push(product);
        }
        *count += 1;
        *amount += contract.total_amount.unwrap_or_default();
    }
    let mut rows = groups
        .into_iter()
        .map(|(key, (members, count, total_value))| {
            let (name, code) = if members.is_empty() {
                ("Không phân loại".to_owned(), String::new())
            } else {
                let label = family_label(store, &key, &members);
                (label.name.clone(), label.code.clone())
            };
            ProductBreakdown {
                name: if name.trim().is_empty() {
                    "—".into()
                } else {
                    name
                },
                code,
                count,
                total_value,
            }
        })
        .collect::<Vec<_>>();
    rows.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.name.cmp(&right.name))
    });
    rows
}

/// Tám hoạt động gần nhất theo dashboard_service.py::get_dashboard_data.
pub fn recent_activity(store: &Store) -> Vec<RecentActivity> {
    let mut rows = store
        .events
        .values()
        .filter(|event| {
            !matches!(event.event_type.as_str(), "expiring_soon_alert" | "expired")
                && store.contracts.contains_key(&event.contract_id)
        })
        .map(|event| {
            let contract = &store.contracts[&event.contract_id];
            let customer_name = store
                .customers
                .get(&contract.customer_id)
                .map(|customer| {
                    customer
                        .short_name
                        .as_deref()
                        .filter(|name| !name.is_empty())
                        .unwrap_or(&customer.legal_name)
                        .to_owned()
                })
                .unwrap_or_else(|| "—".into());
            RecentActivity {
                event_id: event.id,
                contract_id: contract.id,
                contract_number: contract.contract_number.clone(),
                customer_name,
                event_type: event.event_type.clone(),
                description: event.description.clone().unwrap_or_default(),
                occurred_at: event.occurred_at,
            }
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        b.occurred_at
            .cmp(&a.occurred_at)
            .then_with(|| b.event_id.cmp(&a.event_id))
    });
    rows.truncate(8);
    rows
}
