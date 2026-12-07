//! `message.search` (§8.5): the community's messages the member may read, by text and filters.

use crate::prelude::*;

use super::search_terms::{short_prefix, terms, within_limit};
use crate::limits::{
    SEARCH_CHANNELS_MAX, SEARCH_CONTENT_MAX, SEARCH_CURSOR_MAX, SEARCH_FILTERS_MAX,
    SEARCH_MEMBERS_MAX, SEARCH_PAGE, SEARCH_TERMS_MAX,
};

/// `message.search` (§8.5). Community-scoped; every given filter must hold.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Search {
    /// ≤ 256 scalars: words, `"phrases"` and `prefix*` ([`super::search_terms`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// `from:` written by one of these members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub author_ids: Vec<MemberId>,
    /// `mentions:` naming one of these members.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<MemberId>,
    /// `has:` every one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub has: Vec<HasKind>,
    /// `in:` one of these channels; absent: every channel the member may read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channel_ids: Vec<ChannelId>,
    /// Written by a person (`member`) or by a bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_type: Option<AuthorType>,
    /// Accepted before this time, ms (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Accepted after this time, ms (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Absent: `newest`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SearchSort>,
    /// 1–25; absent: 25.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// A previous page's `next`, with the same query.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// `has:` (§8.5): what a message carries. SPEC: plain strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HasKind {
    /// A `http://` or `https://` link in the text, or a linked embed.
    Link,
    /// An embed.
    Embed,
    /// Any attachment.
    File,
    /// An `image/*` attachment.
    Image,
    /// A `video/*` attachment.
    Video,
    /// An `audio/*` attachment.
    Sound,
    /// A sticker.
    Sticker,
}

/// Who wrote a message (§8.5). SPEC: plain strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorType {
    /// A person.
    Member,
    /// A bot (§8.13).
    Bot,
}

/// The order of hits (§8.5). SPEC: plain strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    /// Newest first.
    #[default]
    Newest,
    /// Oldest first.
    Oldest,
    /// Best match first, newest first among equals: BM25 over the newest 500 readable
    /// matches, with statistics from those matches alone; its pages end after them.
    Relevance,
}

impl Search {
    /// The page size asked for.
    #[must_use]
    pub fn page_size(&self) -> u32 {
        self.limit
            .unwrap_or(u32::try_from(SEARCH_PAGE).unwrap_or(u32::MAX))
    }

    /// The order asked for.
    #[must_use]
    pub fn order(&self) -> SearchSort {
        self.sort.unwrap_or_default()
    }

    /// Whether the search names anything to look for besides its text.
    fn filtered(&self) -> bool {
        !(self.author_ids.is_empty()
            && self.mentions.is_empty()
            && self.has.is_empty()
            && self.channel_ids.is_empty())
            || self.author_type.is_some()
            || self.before.is_some()
            || self.after.is_some()
    }
}

impl Validate for Search {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("content", self.content.as_deref(), (0, SEARCH_CONTENT_MAX))?;
        let content = self.content.as_deref().unwrap_or("");
        if short_prefix(content).is_some() {
            return Err(BodyError::bad(
                "content",
                "a prefix needs 3 letters or digits before its *",
            ));
        }
        let found = terms(content);
        if !within_limit(&found) {
            return Err(BodyError::too_large("content", SEARCH_TERMS_MAX));
        }
        check::count("author_ids", self.author_ids.len(), SEARCH_MEMBERS_MAX)?;
        check::unique("author_ids", &self.author_ids)?;
        check::count("mentions", self.mentions.len(), SEARCH_MEMBERS_MAX)?;
        check::unique("mentions", &self.mentions)?;
        check::count("channel_ids", self.channel_ids.len(), SEARCH_CHANNELS_MAX)?;
        check::unique("channel_ids", &self.channel_ids)?;
        check::unique("has", &self.has)?;
        let filters = found.len()
            + self.author_ids.len()
            + self.mentions.len()
            + self.channel_ids.len()
            + self.has.len();
        check::count("filters", filters, SEARCH_FILTERS_MAX)?;
        if found.is_empty() && !self.filtered() {
            return Err(BodyError::bad("content", "names nothing to search for"));
        }
        for (field, t) in [("before", self.before), ("after", self.after)] {
            t.map_or(Ok(()), |t| check::json_safe(field, t))?;
        }
        if let (Some(after), Some(before)) = (self.after, self.before)
            && after >= before
        {
            return Err(BodyError::bad("after", "must be below before"));
        }
        check::page(self.page_size(), SEARCH_PAGE)?;
        let cursor = self.cursor.as_deref().unwrap_or("0");
        if cursor.is_empty()
            || cursor.len() > SEARCH_CURSOR_MAX
            || !cursor.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(BodyError::bad("cursor", "is not a cursor this host gave"));
        }
        Ok(())
    }
}
