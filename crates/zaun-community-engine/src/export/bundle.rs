//! The bundle format and the export and import passes.

use crate::export::codec::{CHUNK_BYTES, RECORD_MAX};
use crate::export::preview::ImportPreview;
use crate::export::tables::TABLES;

use std::collections::{HashMap, HashSet};
use std::io::{self, Read};

use rusqlite::Connection;
use rusqlite::types::Value;
use zaun_community_protocol::crypto::{Sha3Hasher, content_hash};
use zaun_community_protocol::ids::{AttachmentId, CommunityId};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{
    ExportApproval, ExportManifest, ManifestEntry, Signed, SignedObject,
};

use crate::export::codec::{Chunk, FileChunk, TableChunk};
use crate::export::tables::Kind;

use crate::Engine;
use crate::bot_policy::BotPolicy;
use crate::db::SCHEMA_VERSION;
use crate::repo::communities;
use crate::service::{AdoptError, HostInfo};
use crate::transport::FileRef;

/// Where an export's records go, in order: every chunk, then the manifest.
pub trait RecordSink {
    /// One chunk.
    ///
    /// # Errors
    /// I/O errors.
    fn chunk(&mut self, record: &[u8]) -> io::Result<()>;
    /// The manifest record, always last.
    ///
    /// # Errors
    /// I/O errors.
    fn manifest(&mut self, record: &[u8]) -> io::Result<()>;
}

/// One record of a bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    /// A chunk.
    Chunk(Vec<u8>),
    /// The manifest; nothing may follow it.
    Manifest(Vec<u8>),
}

/// Where an import reads a bundle's records from; read twice.
pub trait RecordSource {
    /// Back to the first record.
    ///
    /// # Errors
    /// I/O errors.
    fn rewind(&mut self) -> io::Result<()>;
    /// The next record; `None` at the end.
    ///
    /// # Errors
    /// I/O errors, or a container that is damaged or truncated.
    fn next_record(&mut self) -> io::Result<Option<Record>>;
}

/// The exporting host's attachment bytes.
pub trait FileSource {
    /// The length of `file`, or `None` when the host no longer has it.
    ///
    /// # Errors
    /// I/O errors other than "not found".
    fn size(&mut self, file: FileRef) -> io::Result<Option<u64>>;
    /// Opens `file` for reading.
    ///
    /// # Errors
    /// I/O errors.
    fn open(&mut self, file: FileRef) -> io::Result<Box<dyn Read + '_>>;
}

/// The importing host's attachment storage. Files are written aside, put in place by
/// [`FileSink::commit`] just before the import commits, and all removed by
/// [`FileSink::discard`] if it does not.
pub trait FileSink {
    /// Starts writing `file` (the previous one is complete).
    ///
    /// # Errors
    /// I/O errors.
    fn create(&mut self, file: FileRef) -> io::Result<()>;
    /// Appends to the file being written.
    ///
    /// # Errors
    /// I/O errors.
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
    /// Puts every written file in place.
    ///
    /// # Errors
    /// I/O errors.
    fn commit(&mut self) -> io::Result<()>;
    /// Removes every file written, in place or not.
    fn discard(&mut self);
}

/// The owner's newer descriptor and delegation naming the importing host, for a bundle taken
/// before the owner published them on the old host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    /// Signed `CommunityDescriptor`.
    pub descriptor: SignedJson,
    /// Signed `HostDelegation` it references.
    pub delegation: SignedJson,
}

/// What an export wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSummary {
    /// The community.
    pub community_id: CommunityId,
    /// Chunks written (the manifest not counted).
    pub chunks: usize,
    /// Bytes of chunks.
    pub bytes: u64,
    /// Member rows.
    pub members: u64,
    /// Message rows.
    pub messages: u64,
    /// Attachments whose bytes went with the bundle.
    pub attachments: u64,
    /// Stored attachments left out because their file was missing or had another length.
    pub missing_files: u64,
    /// `SHA3-256` of the signed manifest's canonical bytes: what the owner's
    /// `ExportApproval` names (§4.10).
    pub manifest_hash: [u8; 32],
}

/// What an import loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportSummary {
    /// The community.
    pub community_id: CommunityId,
    /// The descriptor revision in force.
    pub revision: u64,
    /// The delegation epoch in force.
    pub epoch: u64,
    /// Member rows.
    pub members: u64,
    /// Message rows.
    pub messages: u64,
    /// Attachment files.
    pub attachments: u64,
    /// Hosted bots that will not start once enabled (every bot is imported disabled): their
    /// package did not verify again, or this host's `install_policy` does not let it in.
    pub bots_disabled: u64,
}

/// An export failed; nothing usable was written.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// This host has no such community.
    #[error("this host has no such community")]
    NotFound,
    /// An attachment's file no longer matches its recorded hash.
    #[error("attachment {0} does not match its recorded hash")]
    FileChanged(String),
    /// Writing a record or reading a file failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The database.
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    /// A row or the manifest could not be encoded or signed.
    #[error("encoding failed: {0}")]
    Encode(String),
}

/// An import failed; nothing was written.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// Reading the bundle failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The bundle is not a well-formed `zaun-export/v1` bundle.
    #[error("not a valid bundle: {0}")]
    Format(String),
    /// The manifest's signature does not verify.
    #[error("the manifest signature does not verify")]
    Signature,
    /// The export approval is missing, or is not the current root key's approval of this
    /// bundle (§4.10).
    #[error("the bundle has no valid export approval by the community's current root key")]
    Approval,
    /// A chunk does not match the manifest (named by its manifest entry).
    #[error("chunk {0} does not match the manifest")]
    Chunk(String),
    /// The bundle was written by a host with another schema.
    #[error("the bundle has schema version {found}; this host has {supported}")]
    Schema {
        /// The bundle's.
        found: u32,
        /// This host's.
        supported: u32,
    },
    /// This host already has the community.
    #[error("this host already has that community")]
    Exists,
    /// A row belongs to another community than the manifest's.
    #[error("the bundle holds rows of another community")]
    Tenant,
    /// The descriptor, delegation or signer does not authorise this host.
    #[error(transparent)]
    Adopt(#[from] AdoptError),
    /// The database.
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
}

impl Engine {
    /// Exports community `c` (see the [module](crate::export) documentation). Run it while no client
    /// is served: the host must be stopped so the files and rows agree.
    ///
    /// # Errors
    /// [`ExportError`].
    pub fn export_community(
        &mut self,
        c: CommunityId,
        files: &mut dyn FileSource,
        out: &mut dyn RecordSink,
    ) -> Result<ExportSummary, ExportError> {
        let now = self.clock.now_ms();
        let host = &self.host;
        self.db
            .transaction(|tx| export(tx, host, c, now, files, out))
    }

    /// Imports a bundle (see the [module](crate::export) documentation). `authority` is the owner's
    /// newer pair when the bundle does not carry the one naming this host. `approval` is the
    /// owner's signed `ExportApproval` of this bundle (§4.10): it must verify under the root
    /// key of the descriptor in force and name the community and the manifest's hash.
    ///
    /// # Errors
    /// [`ImportError`]; nothing is written then, and `files` is discarded.
    pub fn import_community(
        &mut self,
        source: &mut dyn RecordSource,
        files: &mut dyn FileSink,
        authority: Option<&Authority>,
        approval: &SignedJson,
    ) -> Result<ImportSummary, ImportError> {
        let manifest = verify(source)?;
        source.rewind()?;
        let now = self.clock.now_ms();
        let host = &self.host;
        let checks = Checks {
            authority,
            approval: Some(approval),
            policy: self.config.bots.as_ref(),
            images: Some(&*self.host.expression_store.0),
        };
        let result = self
            .db
            .transaction(|tx| load(tx, host, &manifest, source, files, &checks, now));
        match &result {
            Ok(summary) => self.host.automod.borrow_mut().forget(summary.community_id),
            Err(_) => files.discard(),
        }
        // Rows arrive with bot secrets opened and are sealed in the same transaction, but
        // the page cache may have spilled them into the WAL first (a bot package is up to
        // 64 MiB): empty it, committed or not. Best effort: the import's outcome stands
        // either way, and a later checkpoint empties it too.
        let _ = self.db.checkpoint();
        result
    }
}

impl Engine {
    /// What [`Engine::import_community`] would load, without keeping any of it: the same two
    /// passes in a transaction that is rolled back, with no attachment file written
    /// (`zaun-host import --dry-run`). The export approval is checked when given; without
    /// one the preview still runs, so an operator can inspect a bundle before the owner
    /// approves it, but the import itself will require it.
    ///
    /// # Errors
    /// [`ImportError`], as the import itself would fail.
    pub fn preview_import(
        &mut self,
        source: &mut dyn RecordSource,
        authority: Option<&Authority>,
        approval: Option<&SignedJson>,
    ) -> Result<ImportPreview, ImportError> {
        let manifest = verify(source)?;
        source.rewind()?;
        let now = self.clock.now_ms();
        let host = &self.host;
        let checks = Checks {
            authority,
            approval,
            policy: self.config.bots.as_ref(),
            images: None,
        };
        let preview = self.db.rolled_back(|tx| {
            let mut files = crate::export::preview::Discard;
            let summary = load(tx, host, &manifest, source, &mut files, &checks, now)?;
            Ok(crate::export::preview::read(tx, summary)?)
        });
        // The rolled-back rows (secrets, messages) may have spilled into the WAL.
        let _ = self.db.checkpoint();
        preview
    }
}

// ---------------------------------------------------------------------------------------
// Export

struct Out<'a> {
    sink: &'a mut dyn RecordSink,
    entries: Vec<ManifestEntry>,
    bytes: u64,
}

impl Out<'_> {
    fn put(&mut self, name: String, record: &[u8]) -> Result<(), ExportError> {
        // A reader refuses a record over RECORD_MAX; fail here instead of writing a bundle
        // that no host can import.
        if record.len() > RECORD_MAX {
            return Err(ExportError::Encode(format!(
                "{name} is {} bytes, over the {RECORD_MAX}-byte record limit",
                record.len()
            )));
        }
        self.sink.chunk(record)?;
        let size = record.len() as u64;
        self.bytes += size;
        self.entries.push(ManifestEntry {
            name,
            size,
            sha3_256: content_hash(record),
        });
        Ok(())
    }
}

fn encoded(e: impl std::fmt::Display) -> ExportError {
    ExportError::Encode(e.to_string())
}

fn value_len(v: &Value) -> usize {
    match v {
        Value::Text(t) => t.len() + 5,
        Value::Blob(b) => b.len() + 5,
        _ => 9,
    }
}

fn position(columns: &[String], name: &str) -> Option<usize> {
    columns.iter().position(|c| c == name)
}

fn export(
    tx: &Connection,
    host: &HostInfo,
    c: CommunityId,
    now: u64,
    files: &mut dyn FileSource,
    sink: &mut dyn RecordSink,
) -> Result<ExportSummary, ExportError> {
    let rec = communities::get(tx, c)?.ok_or(ExportError::NotFound)?;
    let mut out = Out {
        sink,
        entries: Vec::new(),
        bytes: 0,
    };
    let mut summary = ExportSummary {
        community_id: c,
        chunks: 0,
        bytes: 0,
        members: 0,
        messages: 0,
        attachments: 0,
        missing_files: 0,
        manifest_hash: [0; 32],
    };
    let mut attached: Vec<(AttachmentId, u64, [u8; 32])> = Vec::new();
    for (table, kind) in TABLES {
        let columns = crate::export::tables::columns(tx, table, *kind)?;
        let file_cols = (*kind == Kind::Attachments)
            .then(|| {
                Some((
                    position(&columns, "attachment_id")?,
                    position(&columns, "size")?,
                    position(&columns, "sha3_256")?,
                    position(&columns, "state")?,
                ))
            })
            .flatten();
        let mut stmt = tx.prepare(&crate::export::tables::select(table, *kind, &columns))?;
        let mut rows = stmt.query([c.as_bytes()])?;
        let mut chunk = TableChunk {
            table: (*table).to_owned(),
            columns: columns.clone(),
            rows: Vec::new(),
        };
        let (mut size, mut n, mut count) = (0usize, 0usize, 0u64);
        while let Some(row) = rows.next()? {
            let mut values = (0..columns.len())
                .map(|i| row.get::<_, Value>(i))
                .collect::<Result<Vec<_>, _>>()?;
            if *kind == Kind::Expressions {
                let store = &*host.expression_store.0;
                if !super::expressions::export_image(store, c, &columns, &mut values)? {
                    summary.missing_files += 1;
                    continue;
                }
            }
            // A kept file's bytes follow the tables; a relay-only or expired one has none.
            let kept = |st: usize| values.get(st) == Some(&Value::Text("stored".into()));
            if let Some((ia, is, ih, _)) = file_cols.filter(|f| kept(f.3)) {
                let Some(file) = attachment_of(&values, ia, is, ih) else {
                    return Err(ExportError::Encode("a stored attachment row".into()));
                };
                let wanted = FileRef {
                    community: c,
                    attachment: file.0,
                };
                if files.size(wanted)? != Some(file.1) {
                    summary.missing_files += 1;
                    continue;
                }
                attached.push(file);
            }
            size += values.iter().map(value_len).sum::<usize>();
            chunk.rows.push(values);
            count += 1;
            if size >= CHUNK_BYTES {
                out.put(
                    crate::export::codec::table_name(table, n),
                    &crate::export::codec::encode_table(&chunk).map_err(encoded)?,
                )?;
                chunk.rows.clear();
                size = 0;
                n += 1;
            }
        }
        // Every table has at least one chunk, so the importer sees its columns.
        if !chunk.rows.is_empty() || n == 0 {
            out.put(
                crate::export::codec::table_name(table, n),
                &crate::export::codec::encode_table(&chunk).map_err(encoded)?,
            )?;
        }
        match *table {
            "members" => summary.members = count,
            "messages" => summary.messages = count,
            _ => {}
        }
    }
    for (a, len, sha3) in &attached {
        export_file(&mut out, files, c, *a, *len, sha3)?;
    }
    export_packages(tx, &mut out, c)?;
    summary.attachments = attached.len() as u64;
    summary.chunks = out.entries.len();
    summary.bytes = out.bytes;
    let manifest = ExportManifest {
        community_id: c,
        host_public_key: host.public.clone(),
        schema_version: SCHEMA_VERSION,
        revision: rec.revision,
        delegation_epoch: rec.delegation_epoch,
        exported_at: now,
        entries: out.entries,
    }
    .sign(&host.key)
    .map_err(encoded)?;
    let record =
        crate::export::codec::encode_manifest(manifest.bytes(), manifest.signature().as_bytes())
            .map_err(encoded)?;
    out.sink.manifest(&record)?;
    summary.manifest_hash = manifest.hash();
    Ok(summary)
}

fn attachment_of(
    values: &[Value],
    ia: usize,
    is: usize,
    ih: usize,
) -> Option<(AttachmentId, u64, [u8; 32])> {
    let (Value::Blob(id), Value::Integer(size), Value::Blob(hash)) =
        (values.get(ia)?, values.get(is)?, values.get(ih)?)
    else {
        return None;
    };
    Some((
        AttachmentId::from_bytes(id.as_slice().try_into().ok()?),
        u64::try_from(*size).ok()?,
        hash.as_slice().try_into().ok()?,
    ))
}

fn export_file(
    out: &mut Out<'_>,
    files: &mut dyn FileSource,
    c: CommunityId,
    a: AttachmentId,
    len: u64,
    sha3: &[u8; 32],
) -> Result<(), ExportError> {
    let mut reader = files.open(FileRef {
        community: c,
        attachment: a,
    })?;
    let mut hasher = Sha3Hasher::new();
    let mut offset = 0u64;
    let mut n = 0usize;
    let mut buf = vec![0u8; CHUNK_BYTES];
    loop {
        let mut filled = 0;
        while filled < buf.len() {
            let read = reader.read(&mut buf[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        if filled == 0 {
            break;
        }
        let data = &buf[..filled];
        hasher.update(data);
        let chunk = FileChunk {
            attachment: a,
            offset,
            data: data.to_vec(),
        };
        out.put(
            crate::export::codec::file_name(a, n),
            &crate::export::codec::encode_file(&chunk).map_err(encoded)?,
        )?;
        offset += filled as u64;
        n += 1;
    }
    if offset != len || hasher.finalize() != *sha3 {
        return Err(ExportError::FileChanged(a.to_b64()));
    }
    Ok(())
}

/// Every bot package's bytes, in chunks of at most [`CHUNK_BYTES`] (at least one each).
fn export_packages(tx: &Connection, out: &mut Out<'_>, c: CommunityId) -> Result<(), ExportError> {
    let mut stmt =
        tx.prepare("SELECT sha3, bytes FROM bot_packages WHERE community_id = ?1 ORDER BY rowid")?;
    let mut rows = stmt.query([c.as_bytes()])?;
    while let Some(row) = rows.next()? {
        let sha3: [u8; 32] = row
            .get::<_, Vec<u8>>(0)?
            .try_into()
            .map_err(|_| ExportError::Encode("a bot package's hash".into()))?;
        let bytes: Vec<u8> = row.get(1)?;
        let parts: Vec<&[u8]> = if bytes.is_empty() {
            vec![&[]]
        } else {
            bytes.chunks(CHUNK_BYTES).collect()
        };
        let mut offset = 0u64;
        for (n, data) in parts.into_iter().enumerate() {
            let chunk = crate::export::codec::PackageChunk {
                sha3,
                offset,
                data: data.to_vec(),
            };
            out.put(
                crate::export::codec::package_name(&sha3, n),
                &crate::export::codec::encode_package(&chunk).map_err(encoded)?,
            )?;
            offset += data.len() as u64;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Import

fn bad(why: impl Into<String>) -> ImportError {
    ImportError::Format(why.into())
}

/// The first pass: every record read, the manifest verified, every chunk's length and hash
/// compared with it.
fn verify(source: &mut dyn RecordSource) -> Result<Signed<ExportManifest>, ImportError> {
    source.rewind()?;
    let mut seen: Vec<(u64, [u8; 32])> = Vec::new();
    let mut manifest = None;
    while let Some(record) = source.next_record()? {
        if manifest.is_some() {
            return Err(bad("records after the manifest"));
        }
        match record {
            Record::Chunk(b) => seen.push((b.len() as u64, content_hash(&b))),
            Record::Manifest(b) => manifest = Some(b),
        }
    }
    let record = manifest.ok_or_else(|| bad("no manifest: the bundle is truncated"))?;
    let (bytes, sig) =
        crate::export::codec::decode_manifest(&record).map_err(|e| bad(e.to_string()))?;
    // SPEC: §3.3 applies the community's `min_suite`, which is unknown until the bundle's
    // rows are read; the lowest suite is accepted here and `load` checks the manifest's
    // suite against the `min_suite` in force once the community is adopted.
    let signed = ExportManifest::verify_self_signed(&SignedJson { bytes, sig }, 1)
        .map_err(|_| ImportError::Signature)?;
    let m = signed.object();
    if m.schema_version != SCHEMA_VERSION {
        return Err(ImportError::Schema {
            found: m.schema_version,
            supported: SCHEMA_VERSION,
        });
    }
    if m.entries.len() != seen.len() {
        return Err(bad("the manifest lists another number of chunks"));
    }
    for (e, (size, hash)) in m.entries.iter().zip(&seen) {
        if e.size != *size || e.sha3_256 != *hash {
            return Err(ImportError::Chunk(e.name.clone()));
        }
    }
    Ok(signed)
}

/// The file being written and what it must add up to.
struct Writing {
    attachment: AttachmentId,
    expected: (u64, [u8; 32]),
    written: u64,
    parts: usize,
    hasher: Sha3Hasher,
}

/// The largest bot package an import reassembles: a component of
/// [`BOT_COMPONENT_MAX`](zaun_community_protocol::limits::BOT_COMPONENT_MAX) and room for the
/// header, manifest and signature.
pub const PACKAGE_MAX: u64 = zaun_community_protocol::limits::BOT_COMPONENT_MAX as u64 + (1 << 20);

/// The bot package being reassembled.
struct Assembling {
    sha3: [u8; 32],
    bytes: Vec<u8>,
    parts: usize,
}

/// The second pass's state.
struct Loader<'a> {
    c: CommunityId,
    files: &'a mut dyn FileSink,
    table: Option<(usize, usize)>,
    in_files: bool,
    events: HashMap<i64, i64>,
    attachments: HashMap<AttachmentId, (u64, [u8; 32])>,
    done: HashSet<AttachmentId>,
    writing: Option<Writing>,
    /// Packages whose rows came without their bytes, and whether they arrived.
    packages: HashMap<[u8; 32], bool>,
    assembling: Option<Assembling>,
    members: u64,
    messages: u64,
    /// Where expression images go; `None` in a preview.
    images: Option<&'a dyn crate::expression_store::ExpressionStore>,
}

/// What authorises an import besides the bundle: the owner's newer pair, if any, and the
/// root key's export approval (required for an import, optional for a preview).
struct Checks<'a> {
    authority: Option<&'a Authority>,
    approval: Option<&'a SignedJson>,
    policy: Option<&'a BotPolicy>,
    /// Where expression images go; `None` in a preview.
    images: Option<&'a dyn crate::expression_store::ExpressionStore>,
}

fn load(
    tx: &Connection,
    host: &HostInfo,
    manifest: &Signed<ExportManifest>,
    source: &mut dyn RecordSource,
    files: &mut dyn FileSink,
    checks: &Checks<'_>,
    now: u64,
) -> Result<ImportSummary, ImportError> {
    let m = manifest.object();
    let c = m.community_id;
    if communities::get(tx, c)?.is_some() {
        return Err(ImportError::Exists);
    }
    // Rows arrive parents first, but self-references (members, channels) and the owner row
    // may not; every foreign key is checked once, below.
    tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    let mut loader = Loader {
        c,
        files,
        table: None,
        in_files: false,
        events: HashMap::new(),
        attachments: HashMap::new(),
        done: HashSet::new(),
        writing: None,
        packages: HashMap::new(),
        assembling: None,
        members: 0,
        messages: 0,
        images: checks.images,
    };
    let mut i = 0;
    while let Some(record) = source.next_record()? {
        let Record::Chunk(bytes) = record else { break };
        let entry = m
            .entries
            .get(i)
            .ok_or_else(|| bad("more chunks than the manifest lists"))?;
        // The bundle may have changed since the first pass.
        if entry.size != bytes.len() as u64 || entry.sha3_256 != content_hash(&bytes) {
            return Err(ImportError::Chunk(entry.name.clone()));
        }
        let chunk = crate::export::codec::decode(&bytes)
            .map_err(|_| ImportError::Chunk(entry.name.clone()))?;
        if !loader.in_files && !matches!(chunk, Chunk::Table(_)) {
            // The rows are all in: seal the bot secrets before megabytes of files follow.
            crate::db::secrets::seal_plaintext(tx)?;
        }
        loader.load(tx, chunk, &entry.name)?;
        i += 1;
    }
    if i != m.entries.len() {
        return Err(bad("fewer chunks than the manifest lists"));
    }
    loader.end_files()?;
    loader.end_packages(tx)?;
    // The signed manifest names the revision and epoch the exporter held: the community row
    // the bundle carries must be that one, not another the chunks were swapped for.
    let row = communities::get(tx, c)?.ok_or_else(|| bad("the bundle has no community row"))?;
    if row.revision != m.revision || row.delegation_epoch != m.delegation_epoch {
        return Err(bad(
            "the community row is not the revision and epoch the manifest names",
        ));
    }
    // The bundle carries bot secrets and relay descriptions opened; seal them under this
    // host's key, then check the descriptions against this host's file servers.
    crate::db::secrets::seal_plaintext(tx)?;
    crate::export::relay::recheck(tx, host, c, now)?;
    // Sources cleared, packages checked again: counts the hosted bots that will not start
    // once enabled, before every bot is disabled below.
    let bots_disabled = crate::export::bots::settle(tx, c, checks.policy)?;
    // SPEC: §8.13 does not say how bots arrive with a migrated community. The bundle's rows
    // (grants, packages, state) come from the old host and are not this operator's choice:
    // every bot, hosted or external, arrives disabled, and starts once the owner or the
    // operator enables it, under this host's ceiling and package checks.
    crate::repo::bots::disable_all(tx, c)?;
    let authority = checks.authority.map(|a| (&a.descriptor, &a.delegation));
    let adopted = crate::service::adopt(tx, host, c, &m.host_public_key, authority, now)?;
    // §3.3: the manifest was verified before the community's `min_suite` was known; a
    // signature below the `min_suite` in force is refused now.
    if manifest.signature().suite().byte() < adopted.min_suite {
        return Err(ImportError::Signature);
    }
    // §4.10: a host signature alone does not move a community; the current root key must
    // have approved this very bundle.
    if let Some(approval) = checks.approval {
        ExportApproval::verify_for_import(
            approval,
            &adopted.root,
            &c,
            &manifest.hash(),
            adopted.min_suite,
        )
        .map_err(|_| ImportError::Approval)?;
    }
    let broken: i64 = tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
        r.get(0)
    })?;
    if broken > 0 {
        return Err(bad("rows refer to rows the bundle does not hold"));
    }
    let attachments = loader.done.len() as u64;
    let (members, messages) = (loader.members, loader.messages);
    loader.files.commit()?;
    Ok(ImportSummary {
        community_id: c,
        revision: adopted.revision,
        epoch: adopted.epoch,
        members,
        messages,
        attachments,
        bots_disabled,
    })
}

impl Loader<'_> {
    fn load(&mut self, tx: &Connection, chunk: Chunk, name: &str) -> Result<(), ImportError> {
        match chunk {
            Chunk::Table(t) => self.table(tx, t, name),
            Chunk::File(f) => self.file(f, name),
            Chunk::Package(p) => self.package(tx, p, name),
        }
    }

    fn table(&mut self, tx: &Connection, t: TableChunk, name: &str) -> Result<(), ImportError> {
        let (idx, kind) =
            crate::export::tables::index(&t.table).ok_or_else(|| bad("an unknown table"))?;
        if self.in_files {
            return Err(bad("table rows after attachment bytes"));
        }
        let n = match self.table {
            Some((prev, n)) if prev == idx => n + 1,
            Some((prev, _)) if prev > idx => return Err(bad("tables out of order")),
            _ => 0,
        };
        self.table = Some((idx, n));
        if name != crate::export::codec::table_name(&t.table, n) {
            return Err(ImportError::Chunk(name.to_owned()));
        }
        let columns = crate::export::tables::columns(tx, &t.table, kind)?;
        if t.columns != columns {
            return Err(bad(format!("the columns of {} differ", t.table)));
        }
        let community = position(&columns, "community_id").ok_or_else(|| bad("no community"))?;
        let event = position(&columns, "event_id");
        let (insert_cols, skip) = match kind {
            Kind::Events => {
                let e = event.ok_or_else(|| bad("events without event_id"))?;
                let mut cols = columns.clone();
                cols.remove(e);
                (cols, Some(e))
            }
            Kind::Expressions => {
                let cols = columns
                    .iter()
                    .filter(|c| *c != super::expressions::IMAGE)
                    .cloned()
                    .collect();
                (cols, None)
            }
            _ => (columns.clone(), None),
        };
        let mut stmt = tx.prepare_cached(&crate::export::tables::insert(&t.table, &insert_cols))?;
        for mut row in t.rows {
            if row.get(community) != Some(&Value::Blob(self.c.as_bytes().to_vec())) {
                return Err(ImportError::Tenant);
            }
            match kind {
                Kind::Events => {
                    let e = skip.unwrap_or(0);
                    let Value::Integer(old) = row.remove(e) else {
                        return Err(bad("an event without an id"));
                    };
                    stmt.execute(rusqlite::params_from_iter(row.iter()))?;
                    self.events.insert(old, tx.last_insert_rowid());
                    continue;
                }
                Kind::MemberStream => {
                    let e = event.ok_or_else(|| bad("member_stream without event_id"))?;
                    let mapped = match row.get(e) {
                        Some(Value::Integer(old)) => self.events.get(old).copied(),
                        _ => None,
                    }
                    .ok_or_else(|| bad("member_stream refers to an unknown event"))?;
                    row[e] = Value::Integer(mapped);
                }
                Kind::Attachments => {
                    let (Some(ia), Some(is), Some(ih), Some(st)) = (
                        position(&columns, "attachment_id"),
                        position(&columns, "size"),
                        position(&columns, "sha3_256"),
                        position(&columns, "state"),
                    ) else {
                        return Err(bad("attachments without their columns"));
                    };
                    let (a, len, hash) = attachment_of(&row, ia, is, ih)
                        .ok_or_else(|| bad("a malformed attachment row"))?;
                    // A kept file's bytes follow; a relay-only one is its description, an
                    // expired one only its record.
                    match row.get(st) {
                        Some(Value::Text(s)) if s == "stored" => {
                            self.attachments.insert(a, (len, hash));
                        }
                        Some(Value::Text(s)) if s == "relay" || s == "expired" => {}
                        _ => return Err(bad("an attachment that is not stored")),
                    }
                }
                Kind::Packages => {
                    let (Some(ih), Some(ib)) =
                        (position(&columns, "sha3"), position(&columns, "bytes"))
                    else {
                        return Err(bad("bot_packages without their columns"));
                    };
                    let Some(Value::Blob(hash)) = row.get(ih) else {
                        return Err(bad("a bot package without its hash"));
                    };
                    let hash: [u8; 32] = hash
                        .as_slice()
                        .try_into()
                        .map_err(|_| bad("a bot package's hash"))?;
                    if row.get(ib) != Some(&Value::Blob(Vec::new()))
                        || self.packages.insert(hash, false).is_some()
                    {
                        return Err(bad("a bot package row with its bytes, or twice"));
                    }
                }
                Kind::Expressions => {
                    super::expressions::import_image(self.images, self.c, &columns, &mut row)?;
                }
                Kind::Plain | Kind::Audit => {}
            }
            stmt.execute(rusqlite::params_from_iter(row.iter()))?;
            match t.table.as_str() {
                "members" => self.members += 1,
                "messages" => self.messages += 1,
                _ => {}
            }
        }
        Ok(())
    }

    fn file(&mut self, f: FileChunk, name: &str) -> Result<(), ImportError> {
        self.in_files = true;
        if self
            .writing
            .as_ref()
            .is_none_or(|w| w.attachment != f.attachment)
        {
            self.end_file()?;
            let expected = *self
                .attachments
                .get(&f.attachment)
                .ok_or_else(|| bad("bytes of an attachment the bundle does not list"))?;
            if self.done.contains(&f.attachment) {
                return Err(bad("an attachment's bytes twice"));
            }
            self.files.create(FileRef {
                community: self.c,
                attachment: f.attachment,
            })?;
            self.writing = Some(Writing {
                attachment: f.attachment,
                expected,
                written: 0,
                parts: 0,
                hasher: Sha3Hasher::new(),
            });
        }
        let Some(w) = self.writing.as_mut() else {
            return Err(bad("no file"));
        };
        if name != crate::export::codec::file_name(f.attachment, w.parts) {
            return Err(ImportError::Chunk(name.to_owned()));
        }
        let end = w.written.saturating_add(f.data.len() as u64);
        if f.offset != w.written || f.data.is_empty() || end > w.expected.0 {
            return Err(ImportError::Chunk(name.to_owned()));
        }
        w.hasher.update(&f.data);
        w.written = end;
        w.parts += 1;
        self.files.write(&f.data)?;
        Ok(())
    }

    fn end_file(&mut self) -> Result<(), ImportError> {
        if let Some(w) = self.writing.take() {
            if w.written != w.expected.0 || w.hasher.finalize() != w.expected.1 {
                return Err(bad("an attachment's bytes do not match its hash"));
            }
            self.done.insert(w.attachment);
        }
        Ok(())
    }

    fn package(
        &mut self,
        tx: &Connection,
        p: crate::export::codec::PackageChunk,
        name: &str,
    ) -> Result<(), ImportError> {
        self.in_files = true;
        if self.assembling.as_ref().is_none_or(|a| a.sha3 != p.sha3) {
            self.end_package(tx)?;
            match self.packages.get(&p.sha3) {
                Some(false) => {}
                Some(true) => return Err(bad("a bot package's bytes twice")),
                None => return Err(bad("bytes of a bot package the bundle does not list")),
            }
            self.assembling = Some(Assembling {
                sha3: p.sha3,
                bytes: Vec::new(),
                parts: 0,
            });
        }
        let Some(a) = self.assembling.as_mut() else {
            return Err(bad("no package"));
        };
        let end = (a.bytes.len() + p.data.len()) as u64;
        if name != crate::export::codec::package_name(&a.sha3, a.parts)
            || p.offset != a.bytes.len() as u64
            || end > PACKAGE_MAX
        {
            return Err(ImportError::Chunk(name.to_owned()));
        }
        a.bytes.extend_from_slice(&p.data);
        a.parts += 1;
        Ok(())
    }

    fn end_package(&mut self, tx: &Connection) -> Result<(), ImportError> {
        if let Some(a) = self.assembling.take() {
            if content_hash(&a.bytes) != a.sha3 {
                return Err(bad("a bot package's bytes do not match its hash"));
            }
            tx.prepare_cached(
                "UPDATE bot_packages SET bytes = ?3 WHERE community_id = ?1 AND sha3 = ?2",
            )?
            .execute(rusqlite::params![
                self.c.as_bytes(),
                a.sha3.to_vec(),
                a.bytes
            ])?;
            self.packages.insert(a.sha3, true);
        }
        Ok(())
    }

    fn end_packages(&mut self, tx: &Connection) -> Result<(), ImportError> {
        self.end_package(tx)?;
        if self.packages.values().any(|done| !done) {
            return Err(bad("a bot package without its bytes"));
        }
        Ok(())
    }

    fn end_files(&mut self) -> Result<(), ImportError> {
        self.end_file()?;
        if self.done.len() != self.attachments.len() {
            return Err(bad("an attachment without its bytes"));
        }
        Ok(())
    }
}
