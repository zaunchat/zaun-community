//! Moving a community to another host (ADR-0013, migration.md): `zaun-export/v1` bundles.
//!
//! [`Engine::export_community`](crate::Engine::export_community) reads one community in one transaction: its rows (the tables
//! of [`TABLES`], parents first) as table chunks, then the bytes of every attachment the host
//! still stores as file chunks, then an [`ExportManifest`](zaun_community_protocol::signed::ExportManifest) signed by the host key that names
//! every chunk with its length and `SHA3-256`. Invitation secrets were never stored (only
//! their hashes are), so they cannot leave.
//!
//! [`Engine::import_community`](crate::Engine::import_community) reads a bundle twice. The first pass checks the manifest's
//! signature and every chunk's hash before anything is written; the second re-checks each
//! chunk and loads it in one transaction, then requires a descriptor in force that delegates
//! the community to this host, a manifest signer the community's root delegated to, and an
//! `ExportApproval` of this bundle signed by the root key in force (§4.10).
//!
//! The container (where the records are kept, and their encryption at rest) is the caller's:
//! records go out through a [`RecordSink`] and come back through a [`RecordSource`].

mod bots;
mod bundle;
mod codec;
mod expressions;
mod preview;
mod relay;
mod tables;

pub use bundle::{
    Authority, ExportError, ExportSummary, FileSink, FileSource, ImportError, ImportSummary,
    PACKAGE_MAX, Record, RecordSink, RecordSource,
};
pub use codec::{CHUNK_BYTES, RECORD_MAX};
pub use preview::{ImportPreview, PreviewAdmin, PreviewBot};
pub use tables::{HOST_LOCAL, TABLES};
