//! `zaun:bot/expressions` (1.1.0): the community's custom emoji and stickers (specification
//! §8.16). The list is `sync.snapshot`'s `expressions` part; `create` sends the image with
//! `expression.upload` in pieces, then `expression.create`; changes need
//! `MANAGE_EXPRESSIONS`, checked by the engine as for any member.

use crate::prelude::*;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha3::{Digest, Sha3_256};

use super::roles::patch;
use crate::bindings::zaun::bot::expressions::{
    Expression, ExpressionEdit, ExpressionKind, Host, NewExpression,
};
use crate::convert::kind_in;
use crate::link::host_error;

/// The largest piece `expression.upload` takes, bytes.
const PIECE: usize = 47_104;
/// The largest image a bot may send, bytes (above every kind's cap; the host decides).
const IMAGE_MAX: usize = 4 << 20;

fn kind_out(k: ExpressionKind) -> Value {
    match k {
        ExpressionKind::Emoji => json!({ "t": "emoji" }),
        ExpressionKind::Sticker => json!({ "t": "sticker" }),
    }
}

fn expression(v: &Value) -> Expression {
    let u32_of = |k: &str| u32::try_from(v.u64_of(k)).unwrap_or_default();
    Expression {
        expression_id: v.str_of("expression_id"),
        kind: match kind_in(v.get("kind")).as_str() {
            "sticker" => ExpressionKind::Sticker,
            _ => ExpressionKind::Emoji,
        },
        name: v.str_of("name"),
        animated: v.bool_of("animated"),
        mime: v.str_of("mime"),
        size: v.u64_of("size"),
        width: u32_of("width"),
        height: u32_of("height"),
        description: v.opt_str("description"),
        tag: v.opt_str("tag"),
        created_at: v.u64_of("created_at"),
    }
}

impl State {
    /// Sends `image` with `expression.upload`, piece by piece from what the host holds.
    fn upload_image(&self, image: &[u8], sha3: &str) -> Result<(), HostError> {
        let size = image.len();
        let mut offset = 0usize;
        for _ in 0..=size / PIECE + 1 {
            let end = size.min(offset + PIECE);
            let body = json!({
                "sha3_256": sha3,
                "size": size,
                "offset": offset,
                "data": URL_SAFE_NO_PAD.encode(&image[offset..end]),
            });
            let answer = self.send("expression.upload", None, &body)?;
            let received = usize::try_from(answer.u64_of("received")).unwrap_or(usize::MAX);
            if received >= size {
                return Ok(());
            }
            if received <= offset {
                return Err(host_error("INTERNAL", Some("upload made no progress")));
            }
            offset = received;
        }
        Err(host_error("INTERNAL", Some("upload made no progress")))
    }
}

impl Host for State {
    fn list(&mut self) -> Result<Vec<Expression>, HostError> {
        Ok(self
            .snapshot("expressions")?
            .iter()
            .map(expression)
            .collect())
    }

    fn create(&mut self, e: NewExpression) -> Result<Expression, HostError> {
        if e.image.is_empty() || e.image.len() > IMAGE_MAX {
            return Err(host_error("PAYLOAD_TOO_LARGE", Some("image")));
        }
        let sha3 = URL_SAFE_NO_PAD.encode(Sha3_256::digest(&e.image));
        self.upload_image(&e.image, &sha3)?;
        let body = Obj::new()
            .set("kind", kind_out(e.kind))
            .set("name", e.name)
            .set("sha3_256", sha3)
            .set("mime", e.mime)
            .opt("description", e.description)
            .opt("tag", e.tag);
        let answer = self.send("expression.create", None, &Value::from(body))?;
        Ok(expression(&answer))
    }

    fn edit(&mut self, expression_id: String, e: ExpressionEdit) -> Result<Expression, HostError> {
        let body = Obj::new()
            .set("expression_id", expression_id)
            .opt("name", e.name);
        let body = patch(patch(body, "description", e.description), "tag", e.tag);
        let answer = self.send("expression.update", None, &Value::from(body))?;
        Ok(expression(&answer))
    }

    fn delete(&mut self, expression_id: String) -> Result<(), HostError> {
        let body = json!({ "expression_id": expression_id });
        self.send("expression.delete", None, &body).map(drop)
    }
}
