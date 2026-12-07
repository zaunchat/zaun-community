use super::*;

fn failed(detail: &str) -> simplex_client::Error {
    simplex_client::Error::Failed {
        request: simplex_client::RequestKind::SendFile,
        code: simplex_client::ErrorCode::RequestFailed,
        detail: detail.to_owned(),
    }
}

#[test]
fn an_unapproved_file_server_is_told_apart_from_other_refusals() {
    assert_eq!(
        receive_error(&failed("file server not approved")),
        ReceiveError::UnknownServer
    );
    assert!(matches!(
        receive_error(&failed("too many files in transfer")),
        ReceiveError::Failed(_)
    ));
    assert!(matches!(
        receive_error(&simplex_client::Error::Closed),
        ReceiveError::Failed(_)
    ));
}

mod stored_uploads {
    use simplex_client::agent::testing::FakeSmp;
    use simplex_client::xftp::CHUNK_SIZE_0;
    use simplex_client::xftp::description::{
        ChunkReplica, FileChunk, FileDescription, Party, encode_description,
    };
    use zaun_community_protocol::ids::{AttachmentId, CommunityId};

    use super::*;
    use crate::files::relay::relay_name;
    use crate::log::Level;

    /// A file server nothing answers: no request of this test reaches the network.
    const XFTP: &str = "xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@127.0.0.1:1";

    fn file(n: u8) -> FileRef {
        FileRef {
            community: CommunityId::from_bytes([9; 32]),
            attachment: AttachmentId::from_bytes([n; 16]),
        }
    }

    /// A member's upload of 1 000 bytes on [`XFTP`], as the host keeps it.
    fn relay() -> RelayFile {
        let sender = encode_description(&FileDescription {
            party: Party::Sender,
            size: u64::from(CHUNK_SIZE_0),
            digest: vec![3; 64],
            key: vec![4; 32],
            nonce: vec![5; 24],
            chunk_size: CHUNK_SIZE_0,
            chunks: vec![FileChunk {
                chunk_no: 1,
                chunk_size: CHUNK_SIZE_0,
                digest: vec![7; 32],
                replicas: vec![ChunkReplica {
                    server: XFTP.parse().unwrap(),
                    replica_id: vec![1; 24],
                    replica_key: vec![2; 48],
                }],
            }],
            redirect: None,
        });
        RelayFile {
            sender: Zeroizing::new(sender),
            size: 1_000,
            expires_at: 4_000_000_000_000,
        }
    }

    fn stored(dir: &Path, pass: &Passphrase) -> Vec<String> {
        Client::builder(dir)
            .key(pass.expose())
            .stored_uploads()
            .unwrap()
    }

    #[test]
    fn an_expired_or_purged_relay_upload_leaves_the_simplex_store() {
        let dir = tempfile::tempdir().unwrap();
        let pass = Passphrase::new(Zeroizing::new("a store passphrase".into())).unwrap();
        let server = FakeSmp::new();
        let builder = SimplexTransport::builder(dir.path(), "host", &pass, Logger::new(Level::Off));
        let client = builder.start_in_memory_with_file_servers(&server, &[XFTP.to_owned()]);
        let t = SimplexTransport::started(client).unwrap();
        let (expired, purged, kept) = (file(1), file(2), file(3));
        for f in [expired, purged, kept] {
            t.adopt(&relay_name(f), "a.png", &relay()).unwrap();
        }
        // Expiry (and a keep) is `Control::ForgetRelay`: the running client forgets it.
        t.forget_relay(&relay_name(expired));
        t.close();
        let mut left = stored(dir.path(), &pass);
        left.sort();
        assert_eq!(left, [relay_name(purged), relay_name(kept)]);
        // A purge runs with the client stopped: the store forgets every upload of the
        // community's attachments, and no other.
        let released =
            SimplexTransport::forget_stored(dir.path(), &pass, &[expired, purged], &[]).unwrap();
        assert_eq!(released, 1);
        assert_eq!(stored(dir.path(), &pass), [relay_name(kept)]);
    }
}
