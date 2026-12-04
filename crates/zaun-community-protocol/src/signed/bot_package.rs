//! `BotPackage` (ctx `zaun/v1/bot-package`, specification §4.9, ADR-0019): the signed header
//! of a bot package. It names the bot, its version and publisher, the WIT world it targets,
//! and the `SHA3-256` of the manifest and the component, so the publisher's signature covers
//! the whole `.zbot` file.

mod container;
mod rules;

pub use container::{
    PACKAGE_MAGIC, PACKAGE_VERSION, PackageError, ParsedPackage, VerifiedPackage, parse_package,
    verify_package, write_package, write_unsigned_package,
};
pub use rules::{SUPPORTED_WORLDS, compare_versions, valid_app_id, valid_version, valid_world};

use super::object::{FORMAT_V1, SignedObject, read_format};
use crate::crypto::Context;
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::keys::{PUBLIC_KEY_LEN, PublicKey};

/// The package format this header describes.
pub const PACKAGE_FORMAT: &str = "zaun-bot/v1";
/// Bytes of `app_id` (3–64).
pub const APP_ID_MAX: usize = 64;
/// Bytes of `version`.
pub const VERSION_MAX: usize = 64;
/// Bytes of `world`.
pub const WORLD_MAX: usize = 64;

/// The signed header of a bot package (§4.9), signed by the publisher key inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotPackage {
    /// 3: lowercase reverse-DNS, 3–64 bytes.
    pub app_id: String,
    /// 4: Semantic Versioning 2.0.0 without build metadata, ≤ 64 bytes.
    pub version: String,
    /// 5: the publisher key; the signer. `None` (written as `PUBLIC_KEY_LEN` zero bytes) only
    /// in an unsigned development package, whose signature is all zero too.
    pub publisher_key: Option<PublicKey>,
    /// 6: `zaun:bot/bot@<semver>`, ≤ 64 bytes.
    pub world: String,
    /// 7: `SHA3-256` of the manifest bytes.
    pub manifest_sha3: [u8; 32],
    /// 8: `SHA3-256` of the component bytes.
    pub component_sha3: [u8; 32],
    /// 9: ms since the epoch.
    pub created_at: u64,
}

impl BotPackage {
    /// The field rules of §4.9; the failing field's name.
    fn check(&self) -> Result<(), &'static str> {
        if !valid_app_id(&self.app_id) {
            return Err("app_id");
        }
        if !valid_version(&self.version) {
            return Err("version");
        }
        if !valid_world(&self.world) {
            return Err("world");
        }
        Ok(())
    }
}

impl Encode for BotPackage {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        self.check().map_err(EncodeError::Invalid)?;
        w.u8(FORMAT_V1);
        w.string(PACKAGE_FORMAT, PACKAGE_FORMAT.len())?;
        w.string(&self.app_id, APP_ID_MAX)?;
        w.string(&self.version, VERSION_MAX)?;
        match &self.publisher_key {
            Some(key) => w.put(key)?,
            None => w.fixed(&[0; PUBLIC_KEY_LEN]),
        }
        w.string(&self.world, WORLD_MAX)?;
        w.fixed(&self.manifest_sha3);
        w.fixed(&self.component_sha3);
        w.u64(self.created_at);
        Ok(())
    }
}

impl Decode for BotPackage {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        if r.string(PACKAGE_FORMAT.len())? != PACKAGE_FORMAT {
            return Err(DecodeError::Invalid("package_format"));
        }
        let package = Self {
            app_id: r.string(APP_ID_MAX)?.to_owned(),
            version: r.string(VERSION_MAX)?.to_owned(),
            publisher_key: read_publisher_key(r)?,
            world: r.string(WORLD_MAX)?.to_owned(),
            manifest_sha3: r.array()?,
            component_sha3: r.array()?,
            created_at: r.u64()?,
        };
        package.check().map_err(DecodeError::Invalid)?;
        Ok(package)
    }
}

/// A publisher key, or the all-zero placeholder of an unsigned package (suite byte 0, which
/// no key has).
fn read_publisher_key(r: &mut Reader<'_>) -> Result<Option<PublicKey>, DecodeError> {
    if r.peek_u8()? != 0 {
        return r.get().map(Some);
    }
    if r.fixed(PUBLIC_KEY_LEN)?.iter().any(|b| *b != 0) {
        return Err(DecodeError::UnknownSuite(0));
    }
    Ok(None)
}

impl SignedObject for BotPackage {
    const CONTEXT: Context = Context::BotPackage;
}
