//! Catalog services. Callers hold Store exclusion throughout.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    dto::{
        DeleteInput, DeleteResult, Id, Product, ProductFilter, ProductSave, SetActive, Variant,
        VariantFilter,
    },
    error::{ApiError, Result},
    money::Money,
    search::literal_search_term,
    state::{Gate, Store},
    time::UtcMicros,
};

fn snapshot<'a>(store: &'a Store, session_id: &str) -> Result<Transaction<'a>> {
    store
        .authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)
        .map(|(transaction, _)| transaction)
}

fn project_variant(row: &rusqlite::Row<'_>, offset: usize) -> Result<Variant> {
    Ok(Variant {
        id: Id::new(row.get(offset)?)?,
        product: Id::new(row.get(offset + 1)?)?,
        name: row.get(offset + 2)?,
        price: Money::from_cents(row.get(offset + 3)?)?,
        is_active: row.get(offset + 4)?,
        sort_order: row.get(offset + 5)?,
    })
}

/// Return every matching product with all its actual variants in one read snapshot.
pub fn products_list(
    store: &Store,
    session_id: &str,
    input: &ProductFilter,
) -> Result<Vec<Product>> {
    let order = match input.ordering.as_deref().unwrap_or("name") {
        "name" => "p.name ASC",
        "-name" => "p.name DESC",
        "price" => "p.price_cents ASC",
        "-price" => "p.price_cents DESC",
        "created_at" => "p.created_at ASC",
        "-created_at" => "p.created_at DESC",
        "category" => "p.category ASC",
        "-category" => "p.category DESC",
        _ => return Err(ApiError::validation("ordering", "Invalid ordering.")),
    };
    let search = literal_search_term(input.search.as_deref());
    let transaction = snapshot(store, session_id)?;
    let products = {
        // Only the fixed allowlisted order fragment is interpolated. All input
        // values are bound; EXISTS keeps multiple variant hits duplicate-free.
        let sql = format!(
            "SELECT p.id,p.name,p.category,p.price_cents,p.is_active,p.created_at,p.updated_at, \
             v.id,v.product_id,v.name,v.price_cents,v.is_active,v.sort_order \
             FROM products p LEFT JOIN product_variants v ON v.product_id=p.id \
             WHERE (?1 IS NULL OR instr(fold(p.name), fold(?1)) > 0 \
               OR instr(fold(p.category), fold(?1)) > 0 \
               OR EXISTS(SELECT 1 FROM product_variants matched \
                 WHERE matched.product_id=p.id AND instr(fold(matched.name), fold(?1)) > 0)) \
             AND (?2 IS NULL OR p.category=?2) AND (?3 IS NULL OR p.is_active=?3) \
             ORDER BY {order},p.id ASC,v.sort_order ASC,v.id ASC"
        );
        let mut statement = transaction.prepare(&sql)?;
        let mut rows = statement.query(params![search, input.category, input.is_active])?;
        let mut products: Vec<Product> = Vec::new();
        while let Some(row) = rows.next()? {
            let id = Id::new(row.get(0)?)?;
            if products.last().is_none_or(|product| product.id != id) {
                products.push(Product {
                    id,
                    name: row.get(1)?,
                    category: row.get(2)?,
                    price: Money::from_cents(row.get(3)?)?,
                    is_active: row.get(4)?,
                    created_at: UtcMicros::new(row.get(5)?)?,
                    updated_at: UtcMicros::new(row.get(6)?)?,
                    variants: Vec::new(),
                });
            }
            if row.get::<_, Option<i64>>(7)?.is_some() {
                products
                    .last_mut()
                    .ok_or_else(ApiError::internal)?
                    .variants
                    .push(project_variant(row, 7)?);
            }
        }
        products
    };
    transaction.commit()?;
    Ok(products)
}

/// Return matching variants; filtering by activity includes the parent product's activity.
pub fn variants_list(
    store: &Store,
    session_id: &str,
    input: &VariantFilter,
) -> Result<Vec<Variant>> {
    let transaction = snapshot(store, session_id)?;
    let variants = {
        let mut statement = transaction.prepare(
            "SELECT id,product_id,name,price_cents,is_active,sort_order FROM product_variants \
             WHERE (?1 IS NULL OR product_id=?1) \
             AND (?2 IS NULL OR (is_active AND (SELECT is_active FROM products WHERE id=product_id))=?2) \
             ORDER BY sort_order ASC,id ASC",
        )?;
        let mut rows = statement.query(params![input.product.map(Id::value), input.is_active])?;
        let mut variants = Vec::new();
        while let Some(row) = rows.next()? {
            variants.push(project_variant(row, 0)?);
        }
        variants
    };
    transaction.commit()?;
    Ok(variants)
}

fn trimmed_name<'a>(value: &'a str, field: &str, max: usize, blank: bool) -> Result<&'a str> {
    let value = value.trim();
    if (!blank && value.is_empty()) || value.chars().count() > max {
        return Err(ApiError::validation(field, "Invalid name length."));
    }
    Ok(value)
}

fn name_key(name: &str) -> String {
    crate::search::fold(name)
}

/// Replace the full catalog form atomically, preserving every historical variant link.
pub fn product_save(store: &Store, session_id: &str, input: &ProductSave) -> Result<Product> {
    const MAX_NAME_LENGTH: usize = 80;

    let (transaction, actor_id) = store.authorized_write(session_id, Gate::Admin)?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err(ApiError::validation("name", "Invalid name length."));
    }
    if name.chars().count() > MAX_NAME_LENGTH {
        let mut error = ApiError::new("name_too_long", "Product name is too long.");
        error.details = Some(serde_json::json!({ "max": MAX_NAME_LENGTH }));
        return Err(error);
    }
    let category = trimmed_name(&input.category, "category", 100, true)?;
    let first = input
        .variants
        .first()
        .ok_or_else(|| ApiError::validation("variants", "At least one variant is required."))?;
    let active = input.variants.iter().find(|variant| variant.is_active);
    if input.is_active && active.is_none() {
        return Err(ApiError::validation(
            "variants",
            "An active product requires an active variant.",
        ));
    }
    let price = active.unwrap_or(first).price.positive()?;
    let mut retained = BTreeSet::new();
    for (position, variant) in input.variants.iter().enumerate() {
        trimmed_name(&variant.name, "variants", 100, false)?;
        variant.price.positive()?;
        i64::try_from(position)
            .map_err(|_| ApiError::validation("variants", "Too many variants."))?;
        if let Some(id) = variant.id {
            if input.id.is_none() || !retained.insert(id.value()) {
                return Err(ApiError::validation(
                    "variants",
                    "Invalid variant identifier.",
                ));
            }
        }
    }
    let key = name_key(name);
    let mut name_changed = true;
    let mut existing = BTreeMap::new();
    // The product and its sizes as they were, for the audit log.
    let mut previous: Option<(String, String, bool)> = None;
    let mut previous_sizes: BTreeMap<i64, (String, i64, bool)> = BTreeMap::new();
    if let Some(id) = input.id {
        let before: (String, String, bool) = transaction
            .query_row(
                "SELECT name,category,is_active FROM products WHERE id=?1",
                [id.value()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| ApiError::new("not_found", "Product was not found."))?;
        name_changed = name_key(&before.0) != key;
        previous = Some(before);
        let mut statement = transaction.prepare(
            "SELECT v.id,EXISTS(SELECT 1 FROM sale_items i WHERE i.variant_id=v.id), \
             v.name,v.price_cents,v.is_active \
             FROM product_variants v WHERE v.product_id=?1 ORDER BY v.id",
        )?;
        let mut rows = statement.query([id.value()])?;
        while let Some(row) = rows.next()? {
            let variant = Id::new(row.get(0)?)?.value();
            existing.insert(variant, row.get::<_, bool>(1)?);
            previous_sizes.insert(variant, (row.get(2)?, row.get(3)?, row.get(4)?));
        }
    }
    if retained.iter().any(|id| !existing.contains_key(id)) {
        return Err(ApiError::validation(
            "variants",
            "Invalid variant identifier.",
        ));
    }
    let omitted: Vec<i64> = existing
        .keys()
        .filter(|id| !retained.contains(id))
        .copied()
        .collect();
    let protected: Vec<i64> = omitted.iter().filter(|id| existing[id]).copied().collect();
    if !protected.is_empty() {
        let mut error = ApiError::new("protected_history", "Retain variants used in sale history.");
        error.details = Some(serde_json::json!({ "variant_ids": protected }));
        return Err(error);
    }

    // Imports can contain duplicates. A save that keeps the same key is still allowed.
    if name_changed {
        let mut statement = transaction
            .prepare("SELECT name FROM products WHERE (?1 IS NULL OR id != ?1) ORDER BY id")?;
        let mut rows = statement.query([input.id.map(Id::value)])?;
        while let Some(row) = rows.next()? {
            let stored_name: String = row.get(0)?;
            if name_key(&stored_name) == key {
                let mut error =
                    ApiError::new("duplicate_name", "A product with this name already exists.");
                error.details = Some(serde_json::json!({ "name": stored_name }));
                return Err(error);
            }
        }
    }

    let now = UtcMicros::now();
    let id = if let Some(id) = input.id {
        transaction.execute(
            "UPDATE products SET name=?1,category=?2,price_cents=?3,is_active=?4,updated_at=?5 \
             WHERE id=?6",
            params![
                name,
                category,
                price.cents(),
                input.is_active,
                now.value(),
                id.value()
            ],
        )?;
        id
    } else {
        transaction.execute(
            "INSERT INTO products(name,category,price_cents,is_active,created_at,updated_at) \
             VALUES(?1,?2,?3,?4,?5,?5)",
            params![name, category, price.cents(), input.is_active, now.value()],
        )?;
        Id::new(transaction.last_insert_rowid())?
    };
    let audit = |action: &str, entity: &str, entity_id: i64, details: serde_json::Value| {
        transaction.execute(
            "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
             VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                actor_id.value(),
                action,
                entity,
                entity_id,
                now.value(),
                details.to_string()
            ],
        )
    };
    match &previous {
        None => {
            let sizes: Vec<serde_json::Value> = input
                .variants
                .iter()
                .map(|variant| {
                    serde_json::json!({
                        "name": variant.name.trim(),
                        "price": variant.price,
                        "is_active": variant.is_active,
                    })
                })
                .collect();
            audit(
                "create",
                "product",
                id.value(),
                serde_json::json!({
                    "name": name, "category": category, "is_active": input.is_active,
                    "variants": sizes,
                }),
            )?;
        }
        Some((old_name, old_category, old_active)) => {
            let mut changes = serde_json::Map::new();
            if old_name != name {
                changes.insert(
                    "name".into(),
                    serde_json::json!({"from": old_name, "to": name}),
                );
            }
            if old_category != category {
                changes.insert(
                    "category".into(),
                    serde_json::json!({"from": old_category, "to": category}),
                );
            }
            if *old_active != input.is_active {
                changes.insert(
                    "is_active".into(),
                    serde_json::json!({"from": old_active, "to": input.is_active}),
                );
            }
            if !changes.is_empty() {
                audit("update", "product", id.value(), changes.into())?;
            }
        }
    }
    for (position, variant) in input.variants.iter().enumerate() {
        let order = i64::try_from(position)
            .map_err(|_| ApiError::validation("variants", "Too many variants."))?;
        let size_name = variant.name.trim();
        if let Some((old_name, old_price, old_active)) =
            variant.id.and_then(|v| previous_sizes.get(&v.value()))
        {
            let mut changes = serde_json::Map::new();
            changes.insert("product".into(), name.into());
            changes.insert("name".into(), size_name.into());
            if *old_price != variant.price.cents() {
                changes.insert(
                    "price".into(),
                    serde_json::json!({"from": Money::from_cents(*old_price)?, "to": variant.price}),
                );
            }
            if old_name != size_name {
                changes.insert("renamed_from".into(), old_name.as_str().into());
            }
            if *old_active != variant.is_active {
                changes.insert(
                    "is_active".into(),
                    serde_json::json!({"from": old_active, "to": variant.is_active}),
                );
            }
            if changes.len() > 2 {
                let variant_id = variant.id.ok_or_else(ApiError::internal)?;
                audit("update", "variant", variant_id.value(), changes.into())?;
            }
        }
        if let Some(variant_id) = variant.id {
            transaction.execute(
                "UPDATE product_variants SET name=?1,price_cents=?2,is_active=?3,sort_order=?4 \
                 WHERE id=?5 AND product_id=?6",
                params![
                    variant.name.trim(),
                    variant.price.cents(),
                    variant.is_active,
                    order,
                    variant_id.value(),
                    id.value()
                ],
            )?;
        } else {
            transaction.execute(
                "INSERT INTO product_variants(product_id,name,price_cents,is_active,sort_order) \
                 VALUES(?1,?2,?3,?4,?5)",
                params![
                    id.value(),
                    variant.name.trim(),
                    variant.price.cents(),
                    variant.is_active,
                    order
                ],
            )?;
            if previous.is_some() {
                audit(
                    "create",
                    "variant",
                    transaction.last_insert_rowid(),
                    serde_json::json!({
                        "product": name, "name": size_name, "price": variant.price,
                        "is_active": variant.is_active,
                    }),
                )?;
            }
        }
    }
    for variant_id in omitted {
        transaction.execute(
            "DELETE FROM product_variants WHERE id=?1 AND product_id=?2",
            params![variant_id, id.value()],
        )?;
        let (size_name, price, _) = &previous_sizes[&variant_id];
        audit(
            "delete",
            "variant",
            variant_id,
            serde_json::json!({
                "product": name, "name": size_name, "price": Money::from_cents(*price)?,
                "forced": false, "deleted": true, "deactivated": false,
            }),
        )?;
    }
    let product = project_product(&transaction, id)?;
    transaction.commit()?;
    Ok(product)
}

/// Set a product active or inactive. Turning on a product whose sizes are all off also
/// turns all of its sizes on, resets its price to the first size, and records their ids.
/// Turning on a product with no sizes at all is refused (`variants` validation error).
pub fn product_set_active(store: &Store, session_id: &str, input: &SetActive) -> Result<Product> {
    let (transaction, actor_id) = store.authorized_write(session_id, Gate::Admin)?;
    let current: bool = transaction
        .query_row(
            "SELECT is_active FROM products WHERE id=?1",
            [input.id.value()],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Product was not found."))?;
    if current != input.is_active {
        let now = UtcMicros::now().value();
        let details = if input.is_active {
            let variants: Vec<(i64, i64, bool)> = {
                let mut statement = transaction.prepare(
                    "SELECT id,price_cents,is_active FROM product_variants \
                     WHERE product_id=?1 ORDER BY sort_order ASC,id ASC",
                )?;
                statement
                    .query_map([input.id.value()], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            if variants.is_empty() {
                // Same refusal as `product_save`: nothing is written or audited.
                return Err(ApiError::validation(
                    "variants",
                    "An active product requires an active variant.",
                ));
            }
            if variants.iter().all(|(_, _, active)| !*active) {
                let first_price = variants[0].1;
                let turned_on: Vec<i64> = variants.iter().map(|(id, _, _)| *id).collect();
                transaction.execute(
                    "UPDATE product_variants SET is_active=1 WHERE product_id=?1",
                    [input.id.value()],
                )?;
                transaction.execute(
                    "UPDATE products SET is_active=1,price_cents=?1,updated_at=?2 WHERE id=?3",
                    params![first_price, now, input.id.value()],
                )?;
                serde_json::json!({
                    "is_active": {"from": false, "to": true},
                    "variants_turned_on": turned_on,
                })
            } else {
                transaction.execute(
                    "UPDATE products SET is_active=1 WHERE id=?1",
                    [input.id.value()],
                )?;
                serde_json::json!({"is_active": {"from": false, "to": true}})
            }
        } else {
            transaction.execute(
                "UPDATE products SET is_active=0 WHERE id=?1",
                [input.id.value()],
            )?;
            serde_json::json!({"is_active": {"from": true, "to": false}})
        };
        transaction.execute(
            "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
             VALUES(?1,'update','product',?2,?3,?4)",
            params![actor_id.value(), input.id.value(), now, details.to_string()],
        )?;
    }
    let product = project_product(&transaction, input.id)?;
    transaction.commit()?;
    Ok(product)
}

/// Delete an unused product or, when forced, deactivate a product with sale history.
pub fn product_delete(
    store: &Store,
    session_id: &str,
    input: &DeleteInput,
) -> Result<DeleteResult> {
    let (transaction, actor_id) = store.authorized_write(session_id, Gate::Admin)?;
    let id = input.id.value();
    let (name, is_active): (String, bool) = transaction
        .query_row(
            "SELECT name,is_active FROM products WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Product was not found."))?;
    let has_history: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM sale_items WHERE product_id=?1) \
         OR EXISTS(SELECT 1 FROM product_variants v JOIN sale_items i ON i.variant_id=v.id \
                   WHERE v.product_id=?1)",
        [id],
        |row| row.get(0),
    )?;
    if has_history && !input.force {
        return Err(ApiError::new(
            "protected_history",
            "Product is used in sale history.",
        ));
    }
    let result = DeleteResult {
        id: input.id,
        deleted: !has_history,
        deactivated: has_history,
    };
    let now = UtcMicros::now().value();
    if has_history {
        let needs_deactivation = is_active
            || transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM product_variants WHERE product_id=?1 AND is_active=1)",
                [id],
                |row| row.get::<_, bool>(0),
            )?;
        if !needs_deactivation {
            transaction.commit()?;
            return Ok(result);
        }
        transaction.execute(
            "UPDATE products SET is_active=0,updated_at=?1 WHERE id=?2",
            params![now, id],
        )?;
        transaction.execute(
            "UPDATE product_variants SET is_active=0 WHERE product_id=?1 AND is_active=1",
            [id],
        )?;
    } else {
        transaction.execute("DELETE FROM products WHERE id=?1", [id])?;
    }
    {
        let details = serde_json::json!({
            "name": name,
            "forced": input.force,
            "deleted": result.deleted,
            "deactivated": result.deactivated,
        });
        transaction.execute(
            "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
             VALUES(?1,'delete','product',?2,?3,?4)",
            params![actor_id.value(), id, now, details.to_string()],
        )?;
    }
    transaction.commit()?;
    Ok(result)
}

/// Delete an unused variant or, when forced, deactivate a variant with sale history.
pub fn variant_delete(
    store: &Store,
    session_id: &str,
    input: &DeleteInput,
) -> Result<DeleteResult> {
    let (transaction, actor_id) = store.authorized_write(session_id, Gate::Admin)?;
    let id = input.id.value();
    let (name, is_active, has_history, product_id, product_name): (
        String,
        bool,
        bool,
        i64,
        String,
    ) = transaction
        .query_row(
            "SELECT v.name,v.is_active,EXISTS(SELECT 1 FROM sale_items WHERE variant_id=?1), \
             v.product_id,p.name FROM product_variants v JOIN products p ON p.id=v.product_id \
             WHERE v.id=?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Variant was not found."))?;
    if has_history && !input.force {
        return Err(ApiError::new(
            "protected_history",
            "Variant is used in sale history.",
        ));
    }
    let result = DeleteResult {
        id: input.id,
        deleted: !has_history,
        deactivated: has_history,
    };
    if has_history {
        if !is_active {
            transaction.commit()?;
            return Ok(result);
        }
        transaction.execute("UPDATE product_variants SET is_active=0 WHERE id=?1", [id])?;
    } else {
        transaction.execute("DELETE FROM product_variants WHERE id=?1", [id])?;
    }
    {
        let details = serde_json::json!({
            "name": name,
            "product": product_name,
            "forced": input.force,
            "deleted": result.deleted,
            "deactivated": result.deactivated,
        });
        transaction.execute(
            "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
             VALUES(?1,'delete','variant',?2,?3,?4)",
            params![
                actor_id.value(),
                id,
                UtcMicros::now().value(),
                details.to_string()
            ],
        )?;
    }
    // The size is gone or hidden, so the product may need a new price or switching off.
    refresh_product(&transaction, product_id, actor_id, UtcMicros::now().value())?;
    transaction.commit()?;
    Ok(result)
}

/// Keep a product in step with its sizes after one was deleted or hidden.
/// The product's price is the price of its first active size (same rule as `product_save`).
/// With no active size left, the product is switched off so the sales screen does not
/// offer it. Its old price stays: the table does not allow a price of zero, and a
/// switched-off product is not sold anyway.
/// Writes one activity-log row only when the product really changed.
fn refresh_product(
    transaction: &Transaction<'_>,
    product_id: i64,
    actor_id: Id,
    now: i64,
) -> Result<()> {
    let (old_price, old_active): (i64, bool) = transaction.query_row(
        "SELECT price_cents,is_active FROM products WHERE id=?1",
        [product_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // The first active size, in the order the owner sees the sizes.
    let first_active_price: Option<i64> = transaction
        .query_row(
            "SELECT price_cents FROM product_variants WHERE product_id=?1 AND is_active=1 \
             ORDER BY sort_order ASC,id ASC LIMIT 1",
            [product_id],
            |row| row.get(0),
        )
        .optional()?;
    let (new_price, new_active) = match first_active_price {
        Some(price) => (price, old_active),
        None => (old_price, false),
    };
    if new_price == old_price && new_active == old_active {
        return Ok(());
    }
    transaction.execute(
        "UPDATE products SET price_cents=?1,is_active=?2,updated_at=?3 WHERE id=?4",
        params![new_price, new_active, now, product_id],
    )?;
    let details = serde_json::json!({
        "reason": "variant_removed",
        "price": Money::from_cents(new_price)?,
        "is_active": new_active,
    });
    transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(?1,'update','product',?2,?3,?4)",
        params![actor_id.value(), product_id, now, details.to_string()],
    )?;
    Ok(())
}

fn project_product(transaction: &Transaction<'_>, id: Id) -> Result<Product> {
    let (name, category, price, is_active, created_at, updated_at) = transaction.query_row(
        "SELECT name,category,price_cents,is_active,created_at,updated_at FROM products WHERE id=?1",
        [id.value()],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?,
            row.get::<_, bool>(3)?, row.get::<_, i64>(4)?, row.get::<_, i64>(5)?)),
    )?;
    let variants = {
        let mut statement = transaction.prepare(
            "SELECT id,product_id,name,price_cents,is_active,sort_order FROM product_variants \
             WHERE product_id=?1 ORDER BY sort_order ASC,id ASC",
        )?;
        let mut rows = statement.query([id.value()])?;
        let mut variants = Vec::new();
        while let Some(row) = rows.next()? {
            variants.push(project_variant(row, 0)?);
        }
        variants
    };
    Ok(Product {
        id,
        name,
        category,
        price: Money::from_cents(price)?,
        is_active,
        created_at: UtcMicros::new(created_at)?,
        updated_at: UtcMicros::new(updated_at)?,
        variants,
    })
}
