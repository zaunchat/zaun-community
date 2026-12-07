//! The catalogue revision (specification §8.16): a hash of every expression, so a client
//! that names the revision it holds gets an empty `sync.snapshot` page when nothing changed.
//! It is derived from the content, so a host restored from a backup or an import never
//! names an old catalogue with a new revision.

use crate::command::object::Expression;
use crate::crypto::Sha3Hasher;

const CONTEXT: &[u8] = b"zaun/expressions-rev/v1\0";

/// The revision of `items`, in any order: base64url of the first 16 bytes of SHA3-256 over
/// the context and each expression's JSON in id order.
#[must_use]
pub fn rev(items: &[Expression]) -> String {
    let mut sorted: Vec<&Expression> = items.iter().collect();
    sorted.sort_by_key(|e| e.expression_id);
    let mut h = Sha3Hasher::new();
    h.update(CONTEXT);
    for e in sorted {
        let json = serde_json::to_vec(e).unwrap_or_default();
        h.update(&(json.len() as u64).to_be_bytes());
        h.update(&json);
    }
    crate::b64::encode(&h.finalize()[..16])
}
