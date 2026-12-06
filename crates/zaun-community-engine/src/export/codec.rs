//! The canonical chunk encodings of a `zaun-export/v1` bundle.
//!
//! ```text
//! table chunk := 0x01 ‖ string table ‖ list<string> columns ‖ u32 rows ‖ rows × columns × value
//! value       := 0x00 (NULL) | 0x01 i64 | 0x02 f64 bits | 0x03 string | 0x04 bytes
//! file chunk  := 0x02 ‖ bytes[16] attachment_id ‖ u64 offset ‖ bytes data
//! package     := 0x03 ‖ bytes[32] sha3 ‖ u64 offset ‖ bytes data
//! manifest    := bytes canonical ExportManifest ‖ bytes signature
//! ```
//!
//! Integers are big-endian (§3.1). Every chunk is named in the manifest with its `SHA3-256`.

use rusqlite::types::Value;
use zaun_community_protocol::encoding::{DecodeError, EncodeError, Reader, Writer};
use zaun_community_protocol::ids::AttachmentId;

/// Target bytes per chunk (a chunk may exceed it by one row).
pub const CHUNK_BYTES: usize = 1 << 20;
/// Largest record a reader accepts.
pub const RECORD_MAX: usize = 16 << 20;

const TABLE: u8 = 0x01;
const FILE: u8 = 0x02;
const PACKAGE: u8 = 0x03;
const NAME_MAX: usize = 64;
const COLUMNS_MAX: usize = 64;

/// Rows of one table.
#[derive(Debug, Clone, PartialEq)]
pub struct TableChunk {
    /// The table.
    pub table: String,
    /// Its columns, in the order of every row.
    pub columns: Vec<String>,
    /// The rows.
    pub rows: Vec<Vec<Value>>,
}

/// Part of one attachment's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk {
    /// The attachment.
    pub attachment: AttachmentId,
    /// Where these bytes start in the file.
    pub offset: u64,
    /// The bytes.
    pub data: Vec<u8>,
}

/// Part of one bot package's bytes (`bot_packages.bytes`, up to 64 MiB: more than a record
/// holds, so its row travels without them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageChunk {
    /// The package's `SHA3-256`, its key in `bot_packages`.
    pub sha3: [u8; 32],
    /// Where these bytes start in the package.
    pub offset: u64,
    /// The bytes.
    pub data: Vec<u8>,
}

/// A decoded chunk.
#[derive(Debug, Clone, PartialEq)]
pub enum Chunk {
    /// Table rows.
    Table(TableChunk),
    /// File bytes.
    File(FileChunk),
    /// Bot package bytes.
    Package(PackageChunk),
}

/// The manifest name of the `n`-th chunk of `table`.
#[must_use]
pub fn table_name(table: &str, n: usize) -> String {
    format!("table/{table}/{n}")
}

/// The manifest name of the `n`-th chunk of attachment `a`.
#[must_use]
pub fn file_name(a: AttachmentId, n: usize) -> String {
    format!("file/{}/{n}", a.to_b64())
}

/// The manifest name of the `n`-th chunk of the bot package `sha3`.
#[must_use]
pub fn package_name(sha3: &[u8; 32], n: usize) -> String {
    format!("package/{}/{n}", zaun_community_protocol::b64::encode(sha3))
}

fn put_value(w: &mut Writer, v: &Value) -> Result<(), EncodeError> {
    match v {
        Value::Null => w.u8(0),
        Value::Integer(i) => {
            w.u8(1);
            w.u64(u64::from_be_bytes(i.to_be_bytes()));
        }
        Value::Real(f) => {
            w.u8(2);
            w.u64(f.to_bits());
        }
        Value::Text(t) => {
            w.u8(3);
            w.string(t, RECORD_MAX)?;
        }
        Value::Blob(b) => {
            w.u8(4);
            w.bytes(b, RECORD_MAX)?;
        }
    }
    Ok(())
}

fn get_value(r: &mut Reader<'_>) -> Result<Value, DecodeError> {
    Ok(match r.u8()? {
        0 => Value::Null,
        1 => Value::Integer(i64::from_be_bytes(r.u64()?.to_be_bytes())),
        2 => Value::Real(f64::from_bits(r.u64()?)),
        3 => Value::Text(r.string(RECORD_MAX)?.to_owned()),
        4 => Value::Blob(r.bytes(RECORD_MAX)?.to_vec()),
        _ => return Err(DecodeError::Invalid("value tag")),
    })
}

/// Encodes a table chunk.
///
/// # Errors
/// [`EncodeError`] when a name, column list or value is over its limit, or a row's width
/// differs from the column count.
pub fn encode_table(chunk: &TableChunk) -> Result<Vec<u8>, EncodeError> {
    let mut w = Writer::new();
    w.u8(TABLE);
    w.string(&chunk.table, NAME_MAX)?;
    w.list(&chunk.columns, COLUMNS_MAX, |w, c| w.string(c, NAME_MAX))?;
    w.u32(u32::try_from(chunk.rows.len()).map_err(|_| EncodeError::Invalid("rows"))?);
    for row in &chunk.rows {
        if row.len() != chunk.columns.len() {
            return Err(EncodeError::Invalid("row width"));
        }
        for v in row {
            put_value(&mut w, v)?;
        }
    }
    Ok(w.into_bytes())
}

/// Encodes a file chunk.
///
/// # Errors
/// [`EncodeError::OverLimit`] for more than [`RECORD_MAX`] bytes.
pub fn encode_file(chunk: &FileChunk) -> Result<Vec<u8>, EncodeError> {
    let mut w = Writer::new();
    w.u8(FILE);
    w.fixed(chunk.attachment.as_bytes());
    w.u64(chunk.offset);
    w.bytes(&chunk.data, RECORD_MAX)?;
    Ok(w.into_bytes())
}

/// Encodes a package chunk.
///
/// # Errors
/// [`EncodeError::OverLimit`] for more than [`RECORD_MAX`] bytes.
pub fn encode_package(chunk: &PackageChunk) -> Result<Vec<u8>, EncodeError> {
    let mut w = Writer::new();
    w.u8(PACKAGE);
    w.fixed(&chunk.sha3);
    w.u64(chunk.offset);
    w.bytes(&chunk.data, RECORD_MAX)?;
    Ok(w.into_bytes())
}

/// Decodes a chunk (canonical: no trailing bytes).
///
/// # Errors
/// [`DecodeError`] for anything that is not a canonical chunk.
pub fn decode(bytes: &[u8]) -> Result<Chunk, DecodeError> {
    let mut r = Reader::new(bytes);
    let chunk = match r.u8()? {
        TABLE => {
            let table = r.string(NAME_MAX)?.to_owned();
            let columns = r.list(COLUMNS_MAX, |r| Ok(r.string(NAME_MAX)?.to_owned()))?;
            let count = r.u32()? as usize;
            // Every value takes at least one byte, so a count beyond the input is malformed.
            if count.saturating_mul(columns.len().max(1)) > r.remaining() {
                return Err(DecodeError::Invalid("row count"));
            }
            let mut rows = Vec::with_capacity(count);
            for _ in 0..count {
                let row = (0..columns.len())
                    .map(|_| get_value(&mut r))
                    .collect::<Result<Vec<_>, _>>()?;
                rows.push(row);
            }
            Chunk::Table(TableChunk {
                table,
                columns,
                rows,
            })
        }
        FILE => Chunk::File(FileChunk {
            attachment: AttachmentId::from_bytes(r.array()?),
            offset: r.u64()?,
            data: r.bytes(RECORD_MAX)?.to_vec(),
        }),
        PACKAGE => Chunk::Package(PackageChunk {
            sha3: r.array()?,
            offset: r.u64()?,
            data: r.bytes(RECORD_MAX)?.to_vec(),
        }),
        _ => return Err(DecodeError::Invalid("chunk kind")),
    };
    r.finish()?;
    Ok(chunk)
}

/// The manifest record: its canonical bytes and its signature.
///
/// # Errors
/// [`EncodeError::OverLimit`] for an oversized manifest.
pub fn encode_manifest(bytes: &[u8], sig: &[u8]) -> Result<Vec<u8>, EncodeError> {
    let mut w = Writer::new();
    w.bytes(bytes, RECORD_MAX)?;
    w.bytes(sig, RECORD_MAX)?;
    Ok(w.into_bytes())
}

/// Splits a manifest record into its bytes and signature.
///
/// # Errors
/// [`DecodeError`] for a malformed record.
pub fn decode_manifest(record: &[u8]) -> Result<(Vec<u8>, Vec<u8>), DecodeError> {
    let mut r = Reader::new(record);
    let bytes = r.bytes(RECORD_MAX)?.to_vec();
    let sig = r.bytes(RECORD_MAX)?.to_vec();
    r.finish()?;
    Ok((bytes, sig))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_round_trip_and_trailing_bytes_are_refused() {
        let t = TableChunk {
            table: "members".into(),
            columns: vec!["a".into(), "b".into(), "c".into(), "d".into(), "e".into()],
            rows: vec![vec![
                Value::Null,
                Value::Integer(-7),
                Value::Real(1.5),
                Value::Text("é".into()),
                Value::Blob(vec![0, 1, 2]),
            ]],
        };
        let bytes = encode_table(&t).unwrap();
        assert_eq!(decode(&bytes).unwrap(), Chunk::Table(t.clone()));
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode(&longer).is_err());
        let f = FileChunk {
            attachment: AttachmentId::from_bytes([9; 16]),
            offset: 4,
            data: vec![1, 2, 3],
        };
        assert_eq!(
            decode(&encode_file(&f).unwrap()).unwrap(),
            Chunk::File(f.clone())
        );
        let p = PackageChunk {
            sha3: [7; 32],
            offset: 1 << 20,
            data: vec![4, 5],
        };
        assert_eq!(
            decode(&encode_package(&p).unwrap()).unwrap(),
            Chunk::Package(p)
        );
        let mut wide = t;
        wide.rows[0].push(Value::Null);
        assert!(encode_table(&wide).is_err());
    }

    #[test]
    fn a_row_count_beyond_the_input_is_refused_before_allocating() {
        let mut w = Writer::new();
        w.u8(TABLE);
        w.string("members", NAME_MAX).unwrap();
        w.list(&["a".to_owned()], COLUMNS_MAX, |w, c| w.string(c, NAME_MAX))
            .unwrap();
        w.u32(u32::MAX);
        assert_eq!(
            decode(&w.into_bytes()),
            Err(DecodeError::Invalid("row count"))
        );
    }
}
