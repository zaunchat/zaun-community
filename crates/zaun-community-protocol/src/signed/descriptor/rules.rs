//! Field limits and rules of the descriptor (specification §4.1).

use super::CommunityDescriptor;
use crate::keys::Suite;
use crate::limits::{COMMUNITY_DESCRIPTION_MAX, COMMUNITY_NAME};
use crate::signed::fields::{Rule, ensure, opt_text_rule, text_bytes, text_rule};

pub(super) const ROTATIONS_MAX: usize = 1;
pub(super) const NAME_BYTES: usize = text_bytes(COMMUNITY_NAME.1);
pub(super) const DESCRIPTION_BYTES: usize = text_bytes(COMMUNITY_DESCRIPTION_MAX);
pub(super) const LANGUAGES_MAX: usize = 8;
pub(super) const LANGUAGE_BYTES: usize = 35;
pub(super) const CATEGORIES_MAX: usize = 8;
const CATEGORY: (usize, usize) = (1, 32);
pub(super) const CATEGORY_BYTES: usize = text_bytes(CATEGORY.1);
pub(super) const RULES_MAX: usize = 20;
const RULE: (usize, usize) = (1, 500);
pub(super) const RULE_BYTES: usize = text_bytes(RULE.1);
const RULES_TOTAL_BYTES: usize = 8_192;
const MODERATION_MAX: usize = 4_000;
pub(super) const MODERATION_BYTES: usize = text_bytes(MODERATION_MAX);
const CONTACT_MAX: usize = 256;
pub(super) const CONTACT_BYTES: usize = text_bytes(CONTACT_MAX);
pub(super) const LINKS_MAX: usize = 4;
pub(super) const LINK_BYTES: usize = 2_048;

/// SPEC: §4.1 only says "BCP 47 tags, each ≤ 35 bytes". A BCP 47 tag is non-empty and made
/// of ASCII letters, digits and hyphens, so we check that much (not the full grammar).
fn language_tag(tag: &str) -> bool {
    (1..=LANGUAGE_BYTES).contains(&tag.len())
        && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// SPEC: "≤ 8 192 bytes encoded in total" is read strictly as the whole encoded field:
/// the `u32` count plus each rule's `u32` length and UTF-8 bytes.
fn rules_encoded_len(rules: &[String]) -> usize {
    rules
        .iter()
        .fold(4, |sum, rule| sum.saturating_add(4 + rule.len()))
}

impl CommunityDescriptor {
    /// Rules checked on both encode and decode.
    pub(super) fn rules(&self) -> Rule {
        ensure(self.revision >= 1, "revision")?;
        ensure(self.rotations.len() <= ROTATIONS_MAX, "rotations")?;
        // SPEC: `min_suite` is a suite byte; §3.1 rejects unknown suite bytes, so only known
        // suites (today `0x01`) are accepted rather than any value ≥ 1.
        ensure(Suite::from_byte(self.min_suite).is_some(), "min_suite")?;
        text_rule(&self.name, COMMUNITY_NAME, "name")?;
        opt_text_rule(
            self.description.as_ref(),
            COMMUNITY_DESCRIPTION_MAX,
            "description",
        )?;
        ensure(self.languages.iter().all(|t| language_tag(t)), "languages")?;
        let categories = self
            .categories
            .iter()
            .all(|c| text_rule(c, CATEGORY, "").is_ok());
        ensure(categories, "categories")?;
        let rules = self.rules.iter().all(|r| text_rule(r, RULE, "").is_ok());
        ensure(
            rules && rules_encoded_len(&self.rules) <= RULES_TOTAL_BYTES,
            "rules",
        )?;
        opt_text_rule(
            self.moderation_policy.as_ref(),
            MODERATION_MAX,
            "moderation_policy",
        )?;
        opt_text_rule(
            self.operator_contact.as_ref(),
            CONTACT_MAX,
            "operator_contact",
        )?;
        opt_text_rule(self.abuse_contact.as_ref(), CONTACT_MAX, "abuse_contact")?;
        ensure(self.protocol_min >= 1, "protocol_min")?;
        ensure(self.protocol_max >= self.protocol_min, "protocol_max")?;
        // SPEC: v1-conformant descriptors have no `public_channel_links`, but the field is
        // experimental rather than forbidden, so up to 4 links are accepted (limits only).
        let links = self.public_channel_links.len() <= LINKS_MAX
            && self
                .public_channel_links
                .iter()
                .all(|l| l.len() <= LINK_BYTES);
        ensure(links, "public_channel_links")
    }
}
