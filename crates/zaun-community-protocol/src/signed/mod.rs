//! Signed objects (specification §4.1–4.10).
//!
//! Each object has a canonical encoding (§3.1) starting with its `format` byte (`0x01`), a
//! fixed signature context (§3.5) and per-field rules checked on both encode and decode, so an
//! object that encodes also decodes. A [`Signed<T>`] only exists after signing or after
//! verifying the signature **before** decoding (§3.6).
//!
//! The pure validity rules take the verifier's state and `now_ms` as parameters:
//! [`validate_descriptor`] / [`validate_pair`] (§4.3), [`verify_chain`] (§4.6),
//! [`MemberKeyRegistration::verify_for_host`] (§4.4) and
//! [`HostSessionProof::verify_for_client`] (§4.5).

mod bot_package;
mod delegation;
mod descriptor;
mod error;
mod export_approval;
mod export_manifest;
mod fields;
mod member_key;
mod member_reauth;
mod object;
mod rotation;
mod session;
mod validity;

pub use bot_package::{
    APP_ID_MAX, BotPackage, PACKAGE_FORMAT, PACKAGE_MAGIC, PACKAGE_VERSION, PackageError,
    ParsedPackage, REVIEW_WORLDS, SUPPORTED_WORLDS, VERSION_MAX, VerifiedPackage, WORLD_MAX,
    compare_versions, host_runs, parse_package, reviews, runs_on, valid_app_id, valid_version,
    valid_world, verify_package, world_line, write_package, write_unsigned_package,
};
pub use delegation::{HostDelegation, Scopes};
pub use descriptor::{
    AdmissionMode, AdmissionSummary, CommunityDescriptor, DelegationRef, Discovery,
    VerificationLevel, claimed_embedded_rotation,
};
pub use error::{
    ApprovalError, RegistrationError, RotationError, SessionProofError, SignedError, ValidityError,
};
pub use export_approval::ExportApproval;
pub use export_manifest::{
    ENTRY_NAME_MAX, EXPORT_FORMAT, ExportManifest, MANIFEST_ENTRIES_MAX, ManifestEntry,
};
pub use member_key::{MemberKeyRegistration, Purpose, RegistrationExpectation};
pub use member_reauth::{MemberReauth, ReauthExpectation};
pub use object::{FORMAT_V1, Signed, SignedObject};
pub use rotation::{ChainHead, RootRotation, SignedRootRotation, claimed_genesis, verify_chain};
pub use session::HostSessionProof;
pub use validity::{
    AcceptedState, CLOCK_SKEW_MS, ValidDescriptor, ValidPair, delegation_expired,
    validate_descriptor, validate_pair,
};
