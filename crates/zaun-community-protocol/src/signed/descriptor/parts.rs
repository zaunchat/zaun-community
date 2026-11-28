//! Descriptor sub-structures (specification §4.1).

use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};

macro_rules! byte_enum {
    ($(#[$doc:meta])* $name:ident, $field:literal { $($(#[$vdoc:meta])* $variant:ident = $value:literal),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum $name {
            $($(#[$vdoc])* $variant = $value),*
        }

        impl Encode for $name {
            fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
                w.u8(*self as u8);
                Ok(())
            }
        }

        impl Decode for $name {
            fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                match r.u8()? {
                    $($value => Ok(Self::$variant),)*
                    _ => Err(DecodeError::Invalid($field)),
                }
            }
        }
    };
}

byte_enum!(
    /// `discovery` (field 17).
    Discovery, "discovery" {
        /// `0x00`: invitation only.
        Private = 0,
        /// `0x01`: reachable by link.
        Unlisted = 1,
        /// `0x02`: may be submitted to directories.
        Listed = 2,
    }
);

byte_enum!(
    /// `AdmissionSummary.mode`.
    AdmissionMode, "admission_summary.mode" {
        /// `0x00`: invitation only.
        InvitationOnly = 0,
        /// `0x01`: approval required.
        ApprovalRequired = 1,
        /// `0x02`: open.
        Open = 2,
    }
);

byte_enum!(
    /// `AdmissionSummary.level`: verification level None … Highest (`governance.md`).
    VerificationLevel, "admission_summary.level" {
        /// `0x00`.
        None = 0,
        /// `0x01`.
        Low = 1,
        /// `0x02`.
        Medium = 2,
        /// `0x03`.
        High = 3,
        /// `0x04`.
        Highest = 4,
    }
);

/// `AdmissionSummary = mode u8 ‖ level u8`: the owner's public claim; the host's policy is
/// authoritative for enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdmissionSummary {
    /// Admission mode.
    pub mode: AdmissionMode,
    /// Verification level.
    pub level: VerificationLevel,
}

impl Encode for AdmissionSummary {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.put(&self.mode)?;
        w.put(&self.level)
    }
}

impl Decode for AdmissionSummary {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            mode: r.get()?,
            level: r.get()?,
        })
    }
}

/// `DelegationRef = epoch u64 ‖ delegation_hash bytes[32]`, where `delegation_hash` is
/// `SHA3-256` of the delegation's canonical bytes (not its signature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DelegationRef {
    /// The delegation's epoch.
    pub epoch: u64,
    /// `SHA3-256(delegation bytes)`.
    pub delegation_hash: [u8; 32],
}

impl Encode for DelegationRef {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u64(self.epoch);
        w.put(&self.delegation_hash)
    }
}

impl Decode for DelegationRef {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            epoch: r.u64()?,
            delegation_hash: r.get()?,
        })
    }
}
