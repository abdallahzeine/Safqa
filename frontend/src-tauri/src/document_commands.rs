//! Strict document command boundary.
#![cfg(windows)]

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

use crate::{
    document_read,
    documents::Doc,
    dto::{self, AuthEnvelope, DocumentGet, DocumentImage},
    error::{ApiError, Result},
    render,
    state::Store,
    time::UtcMicros,
};

pub fn document_get(store: &Store, body: Value) -> Result<Doc> {
    let request = dto::decode::<AuthEnvelope<DocumentGet>>(body)?.request;
    document_read::document_get(store, &request.session_id, &request.input, UtcMicros::now())
}

pub fn document_image(store: &Store, body: Value) -> Result<DocumentImage> {
    let request = dto::decode::<AuthEnvelope<DocumentGet>>(body)?.request;
    let (renderable, ()) = document_read::document_for_render_with(
        store,
        &request.session_id,
        &request.input,
        UtcMicros::now(),
        |_| Ok(()),
    )?;
    let image = render::render_doc(&renderable.doc, renderable.paper, renderable.rtl);
    Ok(DocumentImage {
        width: image.width,
        height: image.height,
        bits: encode_bits(&image.bits)?,
    })
}

fn encode_bits(bits: &[u8]) -> Result<String> {
    let length = base64::encoded_len(bits.len(), true).ok_or_else(ApiError::internal)?;
    let mut encoded = vec![0; length];
    let written = STANDARD
        .encode_slice(bits, &mut encoded)
        .map_err(|_| ApiError::internal())?;
    encoded.truncate(written);
    String::from_utf8(encoded).map_err(|_| ApiError::internal())
}
