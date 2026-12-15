//! A byte encoding of OpenMLS's in-memory storage, to keep a group's state in a database row
//! (the host's public group, a client's own groups).
//!
//! `u32 count ‖ (u32 key length ‖ key ‖ u32 value length ‖ value)*`, keys in ascending order,
//! all lengths big-endian. The entries are OpenMLS's own; this only frames them.

use openmls_memory_storage::MemoryStorage;

/// Encodes every entry; `None` if the storage lock is poisoned or an entry exceeds 4 GiB.
#[must_use]
pub fn encode(storage: &MemoryStorage) -> Option<Vec<u8>> {
    let values = storage.values.read().ok()?;
    let mut entries: Vec<_> = values.iter().collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let mut out = Vec::new();
    out.extend_from_slice(&u32::try_from(entries.len()).ok()?.to_be_bytes());
    for (k, v) in entries {
        for part in [k, v] {
            out.extend_from_slice(&u32::try_from(part.len()).ok()?.to_be_bytes());
            out.extend_from_slice(part);
        }
    }
    Some(out)
}

/// Decodes [`encode`]'s bytes; `None` if they are malformed.
#[must_use]
pub fn decode(mut bytes: &[u8]) -> Option<MemoryStorage> {
    fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        if bytes.len() < n {
            return None;
        }
        let (head, rest) = bytes.split_at(n);
        *bytes = rest;
        Some(head)
    }
    fn len(bytes: &mut &[u8]) -> Option<usize> {
        let b: [u8; 4] = take(bytes, 4)?.try_into().ok()?;
        usize::try_from(u32::from_be_bytes(b)).ok()
    }
    let storage = MemoryStorage::default();
    {
        let mut values = storage.values.write().ok()?;
        for _ in 0..len(&mut bytes)? {
            let k = len(&mut bytes)?;
            let k = take(&mut bytes, k)?.to_vec();
            let v = len(&mut bytes)?;
            let v = take(&mut bytes, v)?.to_vec();
            values.insert(k, v);
        }
    }
    bytes.is_empty().then_some(storage)
}
