//! Strict catalog boundaries; callers hold Store throughout each operation.
#![cfg(windows)]

use crate::{
    catalog,
    dto::{
        self, AuthEnvelope, DeleteInput, DeleteResult, Product, ProductFilter, ProductSave,
        SetActive, Variant, VariantFilter,
    },
    error::Result,
    state::Store,
};
use serde_json::Value;

pub fn products_list(store: &Store, body: Value) -> Result<Vec<Product>> {
    let request = dto::decode::<AuthEnvelope<ProductFilter>>(body)?.request;
    catalog::products_list(store, &request.session_id, &request.input)
}

pub fn variants_list(store: &Store, body: Value) -> Result<Vec<Variant>> {
    let request = dto::decode::<AuthEnvelope<VariantFilter>>(body)?.request;
    catalog::variants_list(store, &request.session_id, &request.input)
}

pub fn product_save(store: &Store, body: Value) -> Result<Product> {
    let request = dto::decode::<AuthEnvelope<ProductSave>>(body)?.request;
    catalog::product_save(store, &request.session_id, &request.input)
}

pub fn product_set_active(store: &Store, body: Value) -> Result<Product> {
    let request = dto::decode::<AuthEnvelope<SetActive>>(body)?.request;
    catalog::product_set_active(store, &request.session_id, &request.input)
}

pub fn product_delete(store: &Store, body: Value) -> Result<DeleteResult> {
    let request = dto::decode::<AuthEnvelope<DeleteInput>>(body)?.request;
    catalog::product_delete(store, &request.session_id, &request.input)
}

pub fn variant_delete(store: &Store, body: Value) -> Result<DeleteResult> {
    let request = dto::decode::<AuthEnvelope<DeleteInput>>(body)?.request;
    catalog::variant_delete(store, &request.session_id, &request.input)
}
