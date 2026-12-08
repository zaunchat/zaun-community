//! Matching a message, name or status against compiled rules (specification §8.17
//! "Matching"). Every step is linear in the text: one pass of the keyword automaton, one
//! search per regex (the `regex` crate never backtracks), one pass for links. The text is at
//! most a message's (4 000 scalars of content plus embed text) or a status's.

use std::ops::Range;

use zaun_community_protocol::limits::AUTOMOD_MATCHED_MAX;

use super::compile::{Compiled, CompiledRule, Matcher, Wild, Words};
use super::normalize::{Folded, is_word};

/// What is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// A message's text, mentions and links (`keyword`, `mention_spam`, `links`).
    Message,
    /// A display name or status text (`member_profile`).
    Profile,
}

/// One message, name or status.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Subject<'a> {
    pub scope: Scope,
    /// The text: a message's content and its embeds' text, one per line.
    pub text: &'a str,
    /// Unique members and roles mentioned, `@everyone` as one.
    pub mentions: usize,
}

/// A rule that matched, and the text that did (the original text, at most
/// [`AUTOMOD_MATCHED_MAX`] scalars).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub rule: usize,
    pub matched: String,
}

/// The rules of `compiled` for `subject`'s scope that `applies` lets through and that
/// match, each with its first match, in rule order.
pub(crate) fn scan(
    compiled: &Compiled,
    subject: &Subject<'_>,
    applies: impl Fn(&CompiledRule) -> bool,
) -> Vec<Hit> {
    let mut folded: Option<Folded> = None;
    let mut hits = Vec::new();
    for (i, rule) in compiled.rules.iter().enumerate() {
        let in_scope = match (&rule.matcher, subject.scope) {
            (Matcher::Words(_), scope) => {
                let profile = matches!(
                    rule.rule.trigger,
                    zaun_community_protocol::command::object::AutomodTrigger::MemberProfile { .. }
                );
                profile == (scope == Scope::Profile)
            }
            (Matcher::Mentions(_) | Matcher::Links { .. }, scope) => scope == Scope::Message,
        };
        if !in_scope || !applies(rule) {
            continue;
        }
        let matched = match &rule.matcher {
            Matcher::Words(words) => {
                let f = folded.get_or_insert_with(|| Folded::of(subject.text));
                word_hit(words, f).map(|r| excerpt(subject.text, f.original_range(r)))
            }
            Matcher::Mentions(max) => {
                (subject.mentions > *max as usize).then(|| format!("{} mentions", subject.mentions))
            }
            Matcher::Links { domains, allow } => {
                link_hit(subject.text, domains, allow).map(|r| excerpt(subject.text, r))
            }
        };
        if let Some(matched) = matched {
            hits.push(Hit { rule: i, matched });
        }
    }
    hits
}

/// At most [`AUTOMOD_MATCHED_MAX`] scalars of `text[range]`.
fn excerpt(text: &str, range: Range<usize>) -> String {
    text.get(range)
        .unwrap_or_default()
        .chars()
        .take(AUTOMOD_MATCHED_MAX)
        .collect()
}

fn char_before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

fn char_after(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

/// `range` widened to the whole words it touches.
fn word_span(text: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start;
    while let Some(c) = char_before(text, start).filter(|c| is_word(*c)) {
        start -= c.len_utf8();
    }
    let mut end = range.end;
    while let Some(c) = char_after(text, end).filter(|c| is_word(*c)) {
        end += c.len_utf8();
    }
    start..end
}

/// Whether the words around `range` are on the allow list.
fn allowed(allow: &[Wild], text: &str, range: Range<usize>) -> bool {
    if allow.is_empty() {
        return false;
    }
    let span = &text[word_span(text, range)];
    allow.iter().any(|a| a.covers(span))
}

/// The first match of `words` in the folded text that the allow list does not excuse, as
/// the whole words it is part of.
fn word_hit(words: &Words, folded: &Folded) -> Option<Range<usize>> {
    let text = folded.text.as_str();
    if let Some(ac) = &words.automaton {
        for m in ac.find_overlapping_iter(text) {
            let key = &words.keys[m.pattern().as_usize()];
            let r = m.range();
            let starts = key.any_before || !char_before(text, r.start).is_some_and(is_word);
            let ends = key.any_after || !char_after(text, r.end).is_some_and(is_word);
            if starts && ends && !allowed(&words.allow, text, r.clone()) {
                return Some(word_span(text, r));
            }
        }
    }
    for re in &words.regex {
        for m in re.find_iter(text) {
            if !m.is_empty() && !allowed(&words.allow, text, m.range()) {
                return Some(m.range());
            }
        }
    }
    None
}

/// Whether `host` is `domain` or one of its subdomains.
fn under(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// The first link of `text` that the rule blocks: to one of `domains` (any link when
/// `domains` is empty) and to none of `allow`.
fn link_hit(text: &str, domains: &[String], allow: &[String]) -> Option<Range<usize>> {
    links(text).into_iter().find_map(|(whole, host)| {
        let listed = domains.is_empty() || domains.iter().any(|d| under(&host, d));
        let excused = allow.iter().any(|d| under(&host, d));
        (listed && !excused).then_some(whole)
    })
}

/// A character that ends a link's host.
fn host_end(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '/' | '?' | '#' | '<' | '>' | '"' | '\'' | ')' | ']' | '\\'
        )
}

/// Every link of `text`, as the host's own rule for `EMBED_LINKS` sees one (a scheme
/// separator `://` or a `www.` prefix, §8.5): its bytes and its lower-case host, without
/// user info, port or a final dot.
pub(crate) fn links(text: &str) -> Vec<(Range<usize>, String)> {
    let lower = text.to_ascii_lowercase();
    let mut starts: Vec<(usize, usize)> = Vec::new();
    for (at, _) in lower.match_indices("://") {
        let scheme = lower[..at]
            .bytes()
            .rev()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
            .count();
        starts.push((at - scheme, at + 3));
    }
    for (at, _) in lower.match_indices("www.") {
        let inside = starts
            .iter()
            .any(|(s, h)| (*s..*h + 1).contains(&at) || *h == at);
        let joined = char_before(&lower, at).is_some_and(|c| c.is_alphanumeric() || c == '.');
        if !inside && !joined {
            starts.push((at, at));
        }
    }
    starts.sort_unstable();
    let mut out = Vec::with_capacity(starts.len());
    for (start, host_at) in starts {
        let rest = &lower[host_at..];
        let host_len = rest.find(host_end).unwrap_or(rest.len());
        let mut host = &rest[..host_len];
        if let Some((_, after)) = host.rsplit_once('@') {
            host = after;
        }
        if let Some((before, _)) = host.split_once(':') {
            host = before;
        }
        let host = host.trim_end_matches('.');
        let end = lower[start..]
            .find(char::is_whitespace)
            .map_or(lower.len(), |n| start + n);
        if !host.is_empty() {
            out.push((start..end, host.to_owned()));
        }
    }
    out
}
