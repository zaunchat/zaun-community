//! The owner-editable descriptor fields.

use crate::signed::{AdmissionMode, AdmissionSummary, Discovery, VerificationLevel};

/// The owner-editable, public fields of a descriptor (§4.1 fields 9–19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescriptorContent {
    /// 2–100 scalars.
    pub name: String,
    /// ≤ 1 000 scalars.
    pub description: Option<String>,
    /// `SHA3-256` of the icon bytes.
    pub icon: Option<[u8; 32]>,
    /// ≤ 8 BCP 47 tags.
    pub languages: Vec<String>,
    /// ≤ 8 topic tags.
    pub categories: Vec<String>,
    /// ≤ 20 rules.
    pub rules: Vec<String>,
    /// ≤ 4 000 scalars.
    pub moderation_policy: Option<String>,
    /// ≤ 256 scalars.
    pub operator_contact: Option<String>,
    /// ≤ 256 scalars.
    pub abuse_contact: Option<String>,
    /// The public admission claim.
    pub admission_summary: AdmissionSummary,
    /// Private, unlisted or listed.
    pub discovery: Discovery,
}

impl DescriptorContent {
    /// A private, invitation-only community named `name` with nothing else set.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            icon: None,
            languages: Vec::new(),
            categories: Vec::new(),
            rules: Vec::new(),
            moderation_policy: None,
            operator_contact: None,
            abuse_contact: None,
            admission_summary: AdmissionSummary {
                mode: AdmissionMode::InvitationOnly,
                level: VerificationLevel::None,
            },
            discovery: Discovery::Private,
        }
    }
}
