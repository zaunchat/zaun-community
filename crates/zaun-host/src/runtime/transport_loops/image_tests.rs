//! Big custom emoji and sticker images (§8.16) on the transport: every member who fetches one
//! gets it from the one upload named by the community and hash (`simplex-client` makes it at
//! the first send and again when the servers are about to expire it), and a deleted image's
//! upload is dropped.

use crossbeam_channel::unbounded;
use zaun_community_engine::transport::Control;
use zaun_community_protocol::expression::image_caption;
use zaun_community_protocol::ids::CommunityId;

use super::files::file_control;
use super::refs::transport_ref;
use crate::files::{Files, image_upload_name};
use crate::log::{Level, Logger};
use crate::runtime::fakes::{Call, FakePort};

#[test]
fn every_fetch_of_a_big_image_names_one_upload_and_deleting_it_drops_the_upload() {
    let (calls_tx, calls) = unbounded();
    let (inbound_tx, _inbound) = unbounded();
    let port = FakePort {
        calls: calls_tx,
        connections: 0,
        friends: Vec::new(),
        refuse_files: None,
    };
    let files = Files::new(std::path::Path::new("/simplex"));
    let (c, sha3) = (CommunityId::from_bytes([1; 32]), [7u8; 32]);
    let log = Logger::new(Level::Off);
    for to in [4, 5] {
        let control = Control::SendImage {
            to: transport_ref(to),
            community: c,
            sha3,
            caption: image_caption(&sha3),
        };
        file_control(control, &port, &files, &inbound_tx, log);
    }
    file_control(
        Control::DropImage { community: c, sha3 },
        &port,
        &files,
        &inbound_tx,
        log,
    );
    let name = image_upload_name(c, &sha3);
    let path = files.image_path(c, &sha3);
    assert!(path.starts_with("/simplex/zaun-expressions"));
    let caption = image_caption(&sha3);
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        [
            Call::SendFile(4, name.clone(), path.clone(), caption.clone()),
            Call::SendFile(5, name.clone(), path, caption),
            Call::DropUpload(name),
        ]
    );
}
