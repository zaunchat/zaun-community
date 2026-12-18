//! Signature contexts (specification §3.5).

/// Whether a context is part of v1 conformance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextStatus {
    /// Defined and used by protocol version 1.
    V1,
    /// Experimental (Appendix A); not part of v1 conformance.
    Experimental,
    /// Reserved for a later milestone; v1 implementations do not produce it.
    Reserved,
}

/// An RFC 10073 `ctx` value of this protocol (specification §3.5). The verifier always
/// supplies the context of the object type it expects; it is never read from the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Context {
    /// `CommunityDescriptor`, signed by the root key.
    Descriptor,
    /// `HostDelegation`, signed by the root key.
    Delegation,
    /// `RootRotation`, signed by the new (pre-committed) root key only.
    RootRotation,
    /// `MemberKeyRegistration`, signed by the member key.
    MemberKey,
    /// `HostSessionProof`, signed by the host key.
    HostSession,
    /// `PublicCheckpoint`, signed by the host key. Experimental.
    Checkpoint,
    /// `MemberReauth`, signed by the member key (migration).
    MemberReauth,
    /// `ExportManifest`, signed by the host key (ADR-0013).
    ExportManifest,
    /// `VerificationAssertion`, signed by a verifier key. Reserved.
    Verification,
    /// `VoiceKeyPackage`, signed by the member key (ADR-0018). Experimental.
    VoiceKeyPackage,
    /// `VoiceSenderKeys`, signed by the member key (ADR-0018). Experimental.
    VoiceSenderKeys,
    /// A sealed `voice.signal` payload, signed by the member key (ADR-0018 §6). Experimental.
    VoiceSignal,
    /// `BotPackage`, signed by a publisher key (ADR-0019, §4.9).
    BotPackage,
    /// A bot registry's `catalog.json`, signed by the registry key. Experimental.
    RegistryCatalog,
    /// `ExportApproval`, signed by the community's current root key (§4.10).
    ExportApproval,
    /// An MLS signature (RFC 9420 `SignWithLabel`) of an encrypted channel's group, made with
    /// the member key as the leaf signature key (ADR-0023). Experimental.
    MlsLeaf,
    /// A member's direct-message request (`dm.request.send`), signed by the requester's member
    /// key (ADR-0025). Experimental.
    DmRequest,
    /// The sealed link answering a direct-message request (`dm.request.accept`), signed by the
    /// recipient's member key (ADR-0025). Experimental.
    DmLink,
}

impl Context {
    /// Every context this crate signs or verifies, not in the §3.5 table's order.
    pub const ALL: [Self; 18] = [
        Self::Descriptor,
        Self::Delegation,
        Self::RootRotation,
        Self::MemberKey,
        Self::HostSession,
        Self::Checkpoint,
        Self::MemberReauth,
        Self::ExportManifest,
        Self::Verification,
        Self::VoiceKeyPackage,
        Self::VoiceSenderKeys,
        Self::VoiceSignal,
        Self::BotPackage,
        Self::RegistryCatalog,
        Self::ExportApproval,
        Self::MlsLeaf,
        Self::DmRequest,
        Self::DmLink,
    ];

    /// The ASCII `ctx` bytes.
    #[must_use]
    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Descriptor => b"zaun/v1/descriptor",
            Self::Delegation => b"zaun/v1/delegation",
            Self::RootRotation => b"zaun/v1/root-rotation",
            Self::MemberKey => b"zaun/v1/member-key",
            Self::HostSession => b"zaun/v1/host-session",
            Self::Checkpoint => b"zaun/v1/checkpoint",
            Self::MemberReauth => b"zaun/v1/member-reauth",
            Self::ExportManifest => b"zaun/v1/export-manifest",
            Self::Verification => b"zaun/v1/verification",
            Self::VoiceKeyPackage => b"zaun/v1/voice-key-package",
            Self::VoiceSenderKeys => b"zaun/v1/voice-sender-keys",
            Self::VoiceSignal => b"zaun/v1/voice-signal",
            Self::BotPackage => b"zaun/v1/bot-package",
            Self::RegistryCatalog => b"zaun/v1/registry-catalog",
            Self::ExportApproval => b"zaun/v1/export-approval",
            Self::MlsLeaf => b"zaun/v1/mls-leaf",
            Self::DmRequest => b"zaun/v1/dm-request",
            Self::DmLink => b"zaun/v1/dm-link",
        }
    }

    /// The status column of the §3.5 table.
    #[must_use]
    pub const fn status(self) -> ContextStatus {
        match self {
            Self::Descriptor
            | Self::Delegation
            | Self::RootRotation
            | Self::MemberKey
            | Self::HostSession
            | Self::MemberReauth
            | Self::ExportManifest
            | Self::BotPackage
            | Self::ExportApproval => ContextStatus::V1,
            Self::Checkpoint
            | Self::VoiceKeyPackage
            | Self::VoiceSenderKeys
            | Self::VoiceSignal
            | Self::RegistryCatalog
            | Self::MlsLeaf
            | Self::DmRequest
            | Self::DmLink => ContextStatus::Experimental,
            Self::Verification => ContextStatus::Reserved,
        }
    }
}
