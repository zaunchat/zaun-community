use simplex_client::xftp::description::{
    ChunkReplica, FileChunk, FileDescription, Party, encode_description,
};
use simplex_client::xftp::{CHUNK_SIZE_0, CHUNK_SIZE_3, prepare_chunk_sizes};
use zaun_community_engine::transport::FileRef;
use zaun_community_engine::{RelayQuery, RelayRefusal};
use zaun_community_protocol::ids::{AttachmentId, CommunityId};
use zaun_community_protocol::limits::{ATTACHMENT_DESCRIPTION_MAX, ATTACHMENT_SIZE_MAX};

use super::{check, max_encrypted, relay_name, relay_of};

const SERVER: &str = "xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@a.example.org:5443";
const OTHER: &str = "xftp://hpq7_4gGJiilmz5Rf-CswuU5kZGkm_zOIooSw6yALRg=@b.example.org";

/// A sender description of a file whose chunks are `sizes`, on `server`.
fn described(party: Party, sizes: &[u32], server: &str) -> String {
    let chunks = sizes
        .iter()
        .zip(1u32..)
        .map(|(size, n)| FileChunk {
            chunk_no: n,
            chunk_size: *size,
            digest: vec![7; 32],
            replicas: vec![ChunkReplica {
                server: server.parse().unwrap(),
                replica_id: vec![1; 24],
                replica_key: vec![2; 48],
            }],
        })
        .collect();
    encode_description(&FileDescription {
        party,
        size: sizes.iter().map(|s| u64::from(*s)).sum(),
        digest: vec![3; 64],
        key: vec![4; 32],
        nonce: vec![5; 24],
        chunk_size: sizes.first().copied().unwrap_or(CHUNK_SIZE_0),
        chunks,
        redirect: None,
    })
}

fn query(description: &str, size: u64, max_bytes: u64) -> Result<(), RelayRefusal> {
    let servers = [SERVER.to_owned()];
    check(&RelayQuery {
        description,
        size,
        max_bytes,
        file_servers: &servers,
    })
}

#[test]
fn a_sender_description_on_a_listed_server_within_the_limit_is_taken() {
    let small = described(Party::Sender, &[CHUNK_SIZE_0], SERVER);
    assert_eq!(query(&small, 1_000, 25 << 20), Ok(()));
}

#[test]
fn a_file_over_the_limit_is_refused_from_its_chunk_sizes_alone() {
    // Declared at 1 KB under a 1 MB limit, but 8 MB of chunks.
    let big = described(Party::Sender, &[CHUNK_SIZE_3, CHUNK_SIZE_3], SERVER);
    assert_eq!(query(&big, 1_000, 1 << 20), Err(RelayRefusal::TooLarge));
    // Declared truthfully, the host's limit still refuses it.
    assert_eq!(query(&big, 8 << 20, 1 << 20), Err(RelayRefusal::TooLarge));
    // Within both, it is taken.
    assert_eq!(query(&big, 8 << 20, 25 << 20), Ok(()));
    assert!(max_encrypted(8 << 20) >= 8 << 20);
}

#[test]
fn a_recipient_description_or_another_server_is_refused() {
    let recipient = described(Party::Recipient, &[CHUNK_SIZE_0], SERVER);
    assert_eq!(
        query(&recipient, 1_000, 1 << 20),
        Err(RelayRefusal::Malformed)
    );
    let elsewhere = described(Party::Sender, &[CHUNK_SIZE_0], OTHER);
    assert_eq!(query(&elsewhere, 1_000, 1 << 20), Err(RelayRefusal::Server));
    assert_eq!(
        query("not a description", 1, 1),
        Err(RelayRefusal::Malformed)
    );
}

#[test]
fn the_sender_description_of_a_file_at_the_protocols_limit_fits_a_command() {
    let sizes = prepare_chunk_sizes(ATTACHMENT_SIZE_MAX + 600);
    let text = described(Party::Sender, &sizes, SERVER);
    // Inside a JSON string every newline takes two bytes.
    let escaped = text.len() + text.matches('\n').count();
    assert!(escaped <= ATTACHMENT_DESCRIPTION_MAX, "{escaped} bytes");
}

#[test]
fn relay_names_round_trip_and_stay_apart_from_the_hosts_own_uploads() {
    let file = FileRef {
        community: CommunityId::from_bytes([1; 32]),
        attachment: AttachmentId::from_bytes([2; 16]),
    };
    assert_eq!(relay_of(&relay_name(file)), Some(file));
    assert_ne!(relay_name(file), super::super::upload_name(file));
    assert_eq!(relay_of(&super::super::upload_name(file)), None);
}
