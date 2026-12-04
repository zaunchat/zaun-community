//! Rich embeds on a message (specification §8.5).
//!
//! An embed is plain data the author writes: a title, text, fields, and pictures. A picture is
//! never a remote URL. `image`, `thumbnail` and the icons name attachments of the same message,
//! so their bytes travel the attachment path and no client ever fetches a third-party URL on
//! its own (which would show the reader's network address to that server). URLs are links a
//! reader may choose to open, never loaded automatically.

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, check};
use crate::ids::AttachmentId;
use crate::limits::{
    COLOR_MAX, EMBED_AUTHOR_NAME, EMBED_DESCRIPTION, EMBED_FIELD_NAME, EMBED_FIELD_VALUE,
    EMBED_FIELDS, EMBED_FOOTER_TEXT, EMBED_TEXT_TOTAL, EMBED_TITLE, EMBED_URL_MAX,
    EMBEDS_PER_MESSAGE,
};

/// An embed (§8.5). Every text is optional, but an embed shows something: a title, a
/// description, an author, a footer, a picture or a field (`color`, `timestamp` and `url`
/// alone do not count).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Embed {
    /// 1–256 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 1–4 096 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The title's link: `https://` only, ≤ 2 048 bytes, no whitespace or control
    /// characters. Needs a `title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// `0x000000`–`0xFFFFFF`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// A time the embed shows, ms since the epoch (< 2^53).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<u64>,
    /// The author line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<EmbedAuthor>,
    /// The footer line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<EmbedFooter>,
    /// The large picture: one of the message's attachments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<AttachmentId>,
    /// The small picture: one of the message's attachments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<AttachmentId>,
    /// Up to 25 fields, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<EmbedField>,
}

/// `author: {name, url?, icon?}` of an embed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbedAuthor {
    /// 1–256 scalars.
    pub name: String,
    /// The name's link, under the same rules as [`Embed::url`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// A small picture: one of the message's attachments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<AttachmentId>,
}

/// `footer: {text, icon?}` of an embed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbedFooter {
    /// 1–2 048 scalars.
    pub text: String,
    /// A small picture: one of the message's attachments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<AttachmentId>,
}

/// `fields: [{name, value, inline}]` of an embed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbedField {
    /// 1–256 scalars.
    pub name: String,
    /// 1–1 024 scalars.
    pub value: String,
    /// Shown next to the neighbouring inline fields rather than on its own line; absent
    /// means `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inline: bool,
}

impl Embed {
    /// The attachments this embed shows, with the field that names each: `embeds.image`,
    /// `embeds.thumbnail`, `embeds.author.icon`, `embeds.footer.icon`.
    pub fn attachments(&self) -> impl Iterator<Item = (&'static str, AttachmentId)> + '_ {
        [
            ("embeds.image", self.image),
            ("embeds.thumbnail", self.thumbnail),
            (
                "embeds.author.icon",
                self.author.as_ref().and_then(|a| a.icon),
            ),
            (
                "embeds.footer.icon",
                self.footer.as_ref().and_then(|f| f.icon),
            ),
        ]
        .into_iter()
        .filter_map(|(field, id)| id.map(|id| (field, id)))
    }

    /// Whether the embed shows nothing but a colour, a time or a bare link.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.author.is_none()
            && self.footer.is_none()
            && self.image.is_none()
            && self.thumbnail.is_none()
            && self.fields.is_empty()
    }

    /// The scalars this embed counts towards [`EMBED_TEXT_TOTAL`].
    fn text_len(&self) -> usize {
        let opt = |s: Option<&String>| s.map_or(0, |s| s.chars().count());
        opt(self.title.as_ref())
            + opt(self.description.as_ref())
            + opt(self.author.as_ref().map(|a| &a.name))
            + opt(self.footer.as_ref().map(|f| &f.text))
            + self
                .fields
                .iter()
                .map(|f| f.name.chars().count() + f.value.chars().count())
                .sum::<usize>()
    }

    /// The state-free rules of one embed.
    fn check(&self) -> Result<(), BodyError> {
        check::opt_text("embeds.title", self.title.as_deref(), EMBED_TITLE)?;
        check::opt_text(
            "embeds.description",
            self.description.as_deref(),
            EMBED_DESCRIPTION,
        )?;
        if let Some(url) = &self.url {
            link("embeds.url", url)?;
            if self.title.is_none() {
                return Err(BodyError::bad("embeds.url", "needs a title"));
            }
        }
        if let Some(color) = self.color {
            check::range("embeds.color", color, 0, COLOR_MAX)?;
        }
        if let Some(timestamp) = self.timestamp {
            check::json_safe("embeds.timestamp", timestamp)?;
        }
        if let Some(author) = &self.author {
            check::text("embeds.author.name", &author.name, EMBED_AUTHOR_NAME)?;
            if let Some(url) = &author.url {
                link("embeds.author.url", url)?;
            }
        }
        if let Some(footer) = &self.footer {
            check::text("embeds.footer.text", &footer.text, EMBED_FOOTER_TEXT)?;
        }
        check::count("embeds.fields", self.fields.len(), EMBED_FIELDS)?;
        for field in &self.fields {
            check::text("embeds.fields.name", &field.name, EMBED_FIELD_NAME)?;
            check::text("embeds.fields.value", &field.value, EMBED_FIELD_VALUE)?;
        }
        if self.is_empty() {
            return Err(BodyError::bad("embeds", "an embed shows nothing"));
        }
        Ok(())
    }
}

/// A link in an embed: `https://` (scheme in any case) and a host, at most
/// [`EMBED_URL_MAX`] bytes, with no whitespace, control character or bidirectional
/// formatting character (which could disguise where the link goes).
pub(crate) fn link(field: &str, url: &str) -> Result<(), BodyError> {
    if url.len() > EMBED_URL_MAX {
        return Err(BodyError::too_large(field, EMBED_URL_MAX));
    }
    let rest = url
        .get(..8)
        .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
        .map(|_| &url[8..]);
    let Some(rest) = rest else {
        return Err(BodyError::bad(field, "must be an https:// link"));
    };
    if rest.is_empty() || rest.starts_with(['/', '?', '#']) {
        return Err(BodyError::bad(field, "has no host"));
    }
    // The authority ends at the first `/`, `?` or `#` (and `\`, which browsers read as `/`).
    // A user name or password in it (`https://user:pass@host`) is refused: it can carry a
    // credential, and `https://trusted.example@evil.example` disguises where the link goes.
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(BodyError::bad(field, "has a user name or password"));
    }
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || is_bidi(c))
    {
        return Err(BodyError::bad(
            field,
            "contains whitespace or a control character",
        ));
    }
    Ok(())
}

/// Unicode bidirectional formatting characters (marks, embeddings, overrides, isolates).
const fn is_bidi(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The bytes of a message's `content` and `embeds` as JSON, counted against
/// [`MESSAGE_JSON_MAX`](crate::limits::MESSAGE_JSON_MAX).
///
/// Writing a parsed value never takes more bytes than the text it was read from (strings,
/// numbers and keys come out in their shortest form, absent and default fields stay absent),
/// so the content and embeds of one `message.send` are always within the limit.
#[must_use]
pub fn message_json_len(content: &str, embeds: &[Embed]) -> usize {
    let len = |r: serde_json::Result<String>| r.map_or(usize::MAX, |s| s.len());
    len(serde_json::to_string(content)).saturating_add(len(serde_json::to_string(embeds)))
}

/// [`message_json_len`] plus the message's components (§8.14), which count against the same
/// [`MESSAGE_JSON_MAX`](crate::limits::MESSAGE_JSON_MAX).
#[must_use]
pub fn message_json_len_with(
    content: &str,
    embeds: &[Embed],
    components: &[super::Component],
) -> usize {
    let extra = if components.is_empty() {
        0
    } else {
        serde_json::to_string(components).map_or(usize::MAX, |s| s.len())
    };
    message_json_len(content, embeds).saturating_add(extra)
}

/// The state-free rules of a message's embeds (§8.5): at most 10, each valid and showing
/// something, at most 6 000 scalars of text in all. With `attachments`, every picture an
/// embed shows must be one of them ([`check_pictures`]).
///
/// # Errors
/// `PAYLOAD_TOO_LARGE` for a text, link or list over its limit (`embeds` with limit 6 000 for
/// the total text); `BAD_REQUEST` for any other broken rule.
pub fn check_embeds(
    embeds: &[Embed],
    attachments: Option<&[AttachmentId]>,
) -> Result<(), BodyError> {
    check::count("embeds", embeds.len(), EMBEDS_PER_MESSAGE)?;
    let mut total = 0usize;
    for embed in embeds {
        embed.check()?;
        total += embed.text_len();
    }
    if total > EMBED_TEXT_TOTAL {
        return Err(BodyError::too_large("embeds", EMBED_TEXT_TOTAL));
    }
    match attachments {
        Some(listed) => check_pictures(embeds, listed),
        None => Ok(()),
    }
}

/// Every picture an embed shows (`image`, `thumbnail`, `author.icon`, `footer.icon`) is one of
/// the message's `attachments`, so it travels the attachment path like any file and nobody
/// fetches it from elsewhere.
///
/// # Errors
/// `BAD_REQUEST` naming the field of the first picture that is not.
pub fn check_pictures(embeds: &[Embed], attachments: &[AttachmentId]) -> Result<(), BodyError> {
    for embed in embeds {
        for (field, id) in embed.attachments() {
            if !attachments.contains(&id) {
                return Err(BodyError::bad(
                    field,
                    "is not one of the message's attachments",
                ));
            }
        }
    }
    Ok(())
}
