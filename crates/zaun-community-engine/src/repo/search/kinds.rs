//! `has:` (specification §8.5): what a message carries, decided in one place from today's
//! attachment model (each attachment's declared media type) and the message's own fields.
//! A new kind (stickers, polls) changes [`condition`] only.

use zaun_community_protocol::command::message::HasKind;

/// The SQL condition, over a `messages` row aliased `m`, that the message has `kind`.
///
/// - `link`: `http://` or `https://` in the text (either case), or an embed or embed author
///   with a link;
/// - `embed`: an embed;
/// - `file`: an attachment; `image`, `video`, `sound`: one declared `image/*`, `video/*`,
///   `audio/*`;
/// - `sticker`: never yet; the protocol has no stickers.
#[must_use]
pub const fn condition(kind: HasKind) -> &'static str {
    match kind {
        HasKind::Link => {
            "(m.content LIKE '%http://%' OR m.content LIKE '%https://%' \
             OR EXISTS (SELECT 1 FROM json_each(m.embeds) e \
             WHERE e.value ->> 'url' IS NOT NULL OR e.value -> 'author' ->> 'url' IS NOT NULL))"
        }
        HasKind::Embed => "m.embeds IS NOT NULL",
        HasKind::File => {
            "EXISTS (SELECT 1 FROM attachments a \
             WHERE a.community_id = m.community_id AND a.message_id = m.message_id)"
        }
        HasKind::Image => {
            "EXISTS (SELECT 1 FROM attachments a WHERE a.community_id = m.community_id \
             AND a.message_id = m.message_id AND a.media_type LIKE 'image/%')"
        }
        HasKind::Video => {
            "EXISTS (SELECT 1 FROM attachments a WHERE a.community_id = m.community_id \
             AND a.message_id = m.message_id AND a.media_type LIKE 'video/%')"
        }
        HasKind::Sound => {
            "EXISTS (SELECT 1 FROM attachments a WHERE a.community_id = m.community_id \
             AND a.message_id = m.message_id AND a.media_type LIKE 'audio/%')"
        }
        HasKind::Sticker => "0",
    }
}
