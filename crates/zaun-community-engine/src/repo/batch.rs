//! Reading the rows of many members with one statement per chunk of ids: a fixed-size `IN`
//! list, padded by repeating the chunk's last id, so the statement text never changes and is
//! compiled once (the connection's statement cache keeps it).

use zaun_community_protocol::ids::MemberId;

/// Ids per statement.
pub(super) const CHUNK: usize = 64;

/// `?{first}, ?{first + 1}, …`: the [`CHUNK`] parameters of one `IN` list.
pub(super) fn placeholders(first: usize) -> String {
    (first..first + CHUNK)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `ids` in chunks of exactly [`CHUNK`], the last one padded with its own last id; none for
/// no ids. Repeated ids select the same rows once (`IN` is a set).
pub(super) fn chunks(ids: &[MemberId]) -> impl Iterator<Item = Vec<&[u8]>> + '_ {
    ids.chunks(CHUNK).map(|chunk| {
        let mut out: Vec<&[u8]> = chunk.iter().map(|m| m.as_bytes().as_slice()).collect();
        if let Some(&last) = out.last() {
            out.resize(CHUNK, last);
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chunk_is_full_and_keeps_every_id() {
        let ids: Vec<MemberId> = (0..=CHUNK as u8)
            .map(|i| MemberId::from_slice(&[i; 16]).unwrap())
            .collect();
        let all: Vec<Vec<&[u8]>> = chunks(&ids).collect();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|c| c.len() == CHUNK));
        assert!(all[1].iter().all(|b| *b == ids[CHUNK].as_bytes()));
        assert_eq!(chunks(&[]).count(), 0);
        assert_eq!(placeholders(2).split(", ").count(), CHUNK);
        assert!(placeholders(2).starts_with("?2, ?3") && placeholders(2).ends_with("?65"));
    }
}
