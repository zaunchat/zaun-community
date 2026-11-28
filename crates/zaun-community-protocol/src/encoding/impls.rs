//! Canonical encodings of primitives, keys and identifiers.

use super::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{Challenge, CommunityId, HostId, Nonce};
use crate::keys::{PUBLIC_KEY_LEN, PublicKey, Suite};

macro_rules! primitive {
    ($($ty:ident),*) => {$(
        impl Encode for $ty {
            fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
                w.$ty(*self);
                Ok(())
            }
        }

        impl Decode for $ty {
            fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                r.$ty()
            }
        }
    )*};
}

primitive!(u8, u16, u32, u64, bool);

impl<const N: usize> Encode for [u8; N] {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.fixed(self);
        Ok(())
    }
}

impl<const N: usize> Decode for [u8; N] {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        r.array()
    }
}

/// `PublicKey` as a field (§3.4): `suite u8 ‖ components`, no length prefix. An unknown suite
/// byte is rejected before the components are read.
impl Encode for PublicKey {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.fixed(self.as_bytes());
        Ok(())
    }
}

impl Decode for PublicKey {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let suite = r.peek_u8()?;
        Suite::from_byte(suite).ok_or(DecodeError::UnknownSuite(suite))?;
        let bytes = r.fixed(PUBLIC_KEY_LEN)?;
        PublicKey::from_bytes(bytes).map_err(|_| DecodeError::UnknownSuite(suite))
    }
}

macro_rules! byte_id {
    ($($ty:ident),*) => {$(
        impl Encode for $ty {
            fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
                w.fixed(self.as_bytes());
                Ok(())
            }
        }

        impl Decode for $ty {
            fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                r.array().map($ty::from_bytes)
            }
        }
    )*};
}

byte_id!(CommunityId, HostId, Nonce, Challenge);
