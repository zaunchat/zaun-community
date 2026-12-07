//! The `WHERE` clause of a search: access bounds, then the member's filters, as SQL text with
//! positional arguments. User text never reaches the SQL text: the FTS5 expression is built
//! from folded words (letters and digits only), each quoted.

use rusqlite::types::Value;
use zaun_community_protocol::command::message::search_terms::Term;
use zaun_community_protocol::command::message::{AuthorType, HasKind};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::search::bounds::{Bound, json};
use crate::repo::search::kinds::condition;

/// What one search asks, after the handler resolved who may read what.
#[derive(Debug, Clone, Copy)]
pub struct Filter<'a> {
    /// The community.
    pub community: CommunityId,
    /// The searching member.
    pub me: MemberId,
    /// Where it may read; nothing outside them matches.
    pub bounds: &'a [Bound],
    /// Words and phrases; empty for a search by filters alone.
    pub terms: &'a [Term],
    /// `from:`.
    pub authors: &'a [MemberId],
    /// `mentions:`.
    pub mentions: &'a [MemberId],
    /// `has:`.
    pub has: &'a [HasKind],
    /// A person or a bot.
    pub author_type: Option<AuthorType>,
    /// Only docs strictly between these ([`super::query::doc_range`]).
    pub docs: (i64, i64),
}

/// SQL text and its positional arguments, in order.
#[derive(Debug, Default)]
pub(super) struct Sql {
    pub text: String,
    pub args: Vec<Value>,
}

impl Sql {
    pub fn push(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn arg(&mut self, text: &str, value: Value) {
        self.text.push_str(text);
        self.args.push(value);
    }

    fn list(&mut self, ids: impl Iterator<Item = Value>) {
        let mut first = true;
        for v in ids {
            self.push(if first { "?" } else { ", ?" });
            self.args.push(v);
            first = false;
        }
    }
}

/// The FTS5 expression of `terms`: each term a quoted phrase, the last word of a prefix term
/// followed by `*`; `None` without terms.
#[must_use]
pub fn match_expr(terms: &[Term]) -> Option<String> {
    let parts: Vec<String> = terms
        .iter()
        .map(|t| {
            let quoted = format!("\"{}\"", t.words.join(" ").replace('"', "\"\""));
            if t.prefix {
                format!("{quoted} *")
            } else {
                quoted
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// `WITH bound …` over the JSON of the filter's bounds.
pub(super) fn with_bounds(sql: &mut Sql, f: &Filter<'_>) {
    sql.arg(
        "WITH bound(ch, rev, low, since, whole) AS MATERIALIZED (SELECT unhex(value ->> 0), \
         value ->> 1, value ->> 2, value ->> 3, value ->> 4 FROM json_each(?)) ",
        Value::Text(json(f.bounds)),
    );
}

/// The conditions every row must meet: within a bound, live, and the filters.
pub(super) fn conditions(sql: &mut Sql, f: &Filter<'_>) {
    let me = Value::Blob(f.me.as_bytes().to_vec());
    sql.arg(
        " AND s.community_id = ?",
        Value::Blob(f.community.as_bytes().to_vec()),
    );
    sql.push(
        " AND m.community_id = s.community_id AND m.message_id = s.message_id \
         AND b.ch = m.channel_id AND b.rev = m.policy_rev \
         AND m.created_seq > b.low AND m.created_at >= b.since AND m.content IS NOT NULL",
    );
    sql.arg(" AND (b.whole OR m.author_member_id = ?", me.clone());
    sql.arg(
        " OR EXISTS (SELECT 1 FROM json_each(m.mentions, '$.members') j WHERE j.value = ?)",
        Value::Text(f.me.to_b64()),
    );
    sql.arg(
        " OR EXISTS (SELECT 1 FROM messages r WHERE r.community_id = m.community_id \
         AND r.message_id = m.reply_to AND r.author_member_id = ?))",
        me,
    );
    if !f.authors.is_empty() {
        sql.push(" AND m.author_member_id IN (");
        sql.list(f.authors.iter().map(|a| Value::Blob(a.as_bytes().to_vec())));
        sql.push(")");
    }
    if !f.mentions.is_empty() {
        sql.push(
            " AND EXISTS (SELECT 1 FROM json_each(m.mentions, '$.members') j WHERE j.value IN (",
        );
        sql.list(f.mentions.iter().map(|a| Value::Text(a.to_b64())));
        sql.push("))");
    }
    for kind in f.has {
        sql.push(" AND ");
        sql.push(condition(*kind));
    }
    if let Some(kind) = f.author_type {
        sql.push(match kind {
            AuthorType::Bot => " AND EXISTS",
            AuthorType::Member => " AND NOT EXISTS",
        });
        sql.push(
            " (SELECT 1 FROM members a WHERE a.community_id = m.community_id \
             AND a.member_id = m.author_member_id AND a.bot_id IS NOT NULL)",
        );
    }
}
