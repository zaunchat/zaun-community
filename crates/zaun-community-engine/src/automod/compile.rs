//! A rule made ready to match: keywords in one Aho-Corasick automaton, each regex compiled
//! once with size limits. [`compile`] is also the save-time check: a rule that does not
//! compile is refused (`BAD_REQUEST` naming the field).

use aho_corasick::{AhoCorasick, MatchKind};
use regex::{Regex, RegexBuilder};
use zaun_community_protocol::command::object::{AutomodRule, AutomodTrigger};

use super::normalize::fold;

/// The compiled program one regex may take, bytes: a pattern above it is refused.
pub(crate) const REGEX_SIZE: usize = 256 * 1024;
/// The lazy DFA's cache per regex, bytes.
const REGEX_DFA: usize = 512 * 1024;
/// Nesting depth of a regex.
const REGEX_NEST: u32 = 32;

/// Why a rule does not compile: the field at fault and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompileError {
    pub field: &'static str,
    pub detail: String,
}

/// A keyword or allow-list entry: its folded text and its wildcards.
#[derive(Debug, Clone)]
pub(crate) struct Wild {
    pub core: String,
    /// `*word`: anything (of the word) may come before.
    pub any_before: bool,
    /// `word*`: anything (of the word) may come after.
    pub any_after: bool,
}

impl Wild {
    /// Parses and folds an entry; `None` when nothing is left once folded.
    fn parse(entry: &str) -> Option<Self> {
        let any_before = entry.starts_with('*');
        let rest = entry.strip_prefix('*').unwrap_or(entry);
        let any_after = rest.ends_with('*');
        let rest = rest.strip_suffix('*').unwrap_or(rest);
        let core = fold(rest);
        (!core.is_empty()).then_some(Self {
            core,
            any_before,
            any_after,
        })
    }

    /// Whether the whole word `word` is this allow-list entry.
    pub fn covers(&self, word: &str) -> bool {
        match (self.any_before, self.any_after) {
            (false, false) => word == self.core,
            (false, true) => word.starts_with(&self.core),
            (true, false) => word.ends_with(&self.core),
            (true, true) => word.contains(&self.core),
        }
    }
}

/// Keywords, regexes and an allow list (the `keyword` and `member_profile` triggers).
/// Keywords with the same folded text are one automaton pattern; `wildcards[i]` lists the
/// `(any_before, any_after)` of pattern `i`'s keywords, without repeats.
#[derive(Debug, Clone)]
pub(crate) struct Words {
    pub wildcards: Vec<Vec<(bool, bool)>>,
    pub automaton: Option<AhoCorasick>,
    pub regex: Vec<Regex>,
    pub allow: Vec<Wild>,
}

/// What a compiled rule looks for.
#[derive(Debug, Clone)]
pub(crate) enum Matcher {
    /// In a message's text, or in a name or status.
    Words(Words),
    /// More unique mentions than this.
    Mentions(u32),
    /// Links: to `domains` (every link when empty), never to `allow`.
    Links {
        domains: Vec<String>,
        allow: Vec<String>,
    },
}

/// One rule, ready.
#[derive(Debug, Clone)]
pub(crate) struct CompiledRule {
    pub rule: AutomodRule,
    pub matcher: Matcher,
}

/// A community's enabled rules, ready, in creation order.
#[derive(Debug, Clone, Default)]
pub(crate) struct Compiled {
    pub rules: Vec<CompiledRule>,
}

impl Compiled {
    /// The enabled rules of `rules` that compile (a stored rule passed [`compile`] when it
    /// was saved; one that no longer does is left out rather than refusing every message).
    pub fn of(rules: Vec<AutomodRule>) -> Self {
        Self {
            rules: rules
                .into_iter()
                .filter(|r| r.enabled)
                .filter_map(|r| compile(r).ok())
                .collect(),
        }
    }
}

/// Compiles `rule`.
///
/// # Errors
/// A keyword or allow entry with nothing left once folded, a regex that does not parse
/// (look-around and backreferences do not exist in this dialect) or is above
/// [`REGEX_SIZE`] compiled, or keywords too many for one automaton.
pub(crate) fn compile(rule: AutomodRule) -> Result<CompiledRule, CompileError> {
    let matcher = match &rule.trigger {
        AutomodTrigger::Keyword {
            keywords,
            regex,
            allow,
        }
        | AutomodTrigger::MemberProfile {
            keywords,
            regex,
            allow,
        } => Matcher::Words(words(keywords, regex, allow)?),
        AutomodTrigger::MentionSpam { max_mentions } => Matcher::Mentions(*max_mentions),
        AutomodTrigger::Links { domains, allow } => Matcher::Links {
            domains: domains.clone(),
            allow: allow.clone(),
        },
    };
    Ok(CompiledRule { rule, matcher })
}

fn wilds(field: &'static str, entries: &[String]) -> Result<Vec<Wild>, CompileError> {
    entries
        .iter()
        .map(|e| {
            Wild::parse(e).ok_or_else(|| CompileError {
                field,
                detail: format!("{e:?} has nothing left once normalised"),
            })
        })
        .collect()
}

fn words(keywords: &[String], regex: &[String], allow: &[String]) -> Result<Words, CompileError> {
    let keys = wilds("trigger.keywords", keywords)?;
    let allow = wilds("trigger.allow", allow)?;
    let mut cores: Vec<String> = Vec::new();
    let mut wildcards: Vec<Vec<(bool, bool)>> = Vec::new();
    for k in keys {
        let flags = (k.any_before, k.any_after);
        match cores.iter().position(|c| *c == k.core) {
            Some(i) if wildcards[i].contains(&flags) => {}
            Some(i) => wildcards[i].push(flags),
            None => {
                cores.push(k.core);
                wildcards.push(vec![flags]);
            }
        }
    }
    let automaton = if cores.is_empty() {
        None
    } else {
        let built = AhoCorasick::builder()
            .match_kind(MatchKind::Standard)
            .build(&cores);
        Some(built.map_err(|e| CompileError {
            field: "trigger.keywords",
            detail: e.to_string(),
        })?)
    };
    let regex = regex
        .iter()
        .map(|p| one_regex(p))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Words {
        wildcards,
        automaton,
        regex,
        allow,
    })
}

/// One pattern, case-insensitive, within the size limits.
fn one_regex(pattern: &str) -> Result<Regex, CompileError> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(REGEX_SIZE)
        .dfa_size_limit(REGEX_DFA)
        .nest_limit(REGEX_NEST)
        .build()
        .map_err(|e| CompileError {
            field: "trigger.regex",
            detail: match e {
                regex::Error::CompiledTooBig(_) => "too large once compiled".to_owned(),
                other => other
                    .to_string()
                    .lines()
                    .last()
                    .unwrap_or("does not parse")
                    .trim()
                    .chars()
                    .take(200)
                    .collect(),
            },
        })
}
