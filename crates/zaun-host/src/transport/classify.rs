//! [`classify`]: one `simplex-client` event as the host sees it.

use simplex_client::{ChatMessage, ChatRef, Event, FileState, MessageBody, SendStatus, types};

use super::{TransportEvent, UploadEnd, wire};

/// Maps one client event onto the seam: Zaun frames from a friend only, never texts.
#[must_use]
pub fn classify(event: Event) -> TransportEvent {
    match event {
        Event::Request(r) => TransportEvent::Request(r.id()),
        Event::FriendAdd(f) => TransportEvent::Opened(f.id(), f.info().pq),
        Event::FriendUpdate(f) => TransportEvent::Changed(f.id(), f.info().pq),
        Event::FriendRemove(f) => TransportEvent::Closed(f.id()),
        Event::Data {
            chat: ChatRef::Direct(id),
            member: None,
            tag,
            json,
        } => wire::frame(&tag, &json).map_or(TransportEvent::Ignored, |frame| {
            TransportEvent::Frame(id, frame.to_owned())
        }),
        Event::SendStatus { handle, status, .. } => match status {
            SendStatus::Refused { code, .. } => TransportEvent::Refused {
                handle: handle.0,
                code: code.to_string(),
            },
            SendStatus::Failed { .. } => {
                TransportEvent::Failed(format!("send {}: not delivered", handle.0))
            }
            SendStatus::Queued { .. } | SendStatus::Sent => TransportEvent::Ignored,
        },
        Event::Message(m) => notice(m.info()).unwrap_or_else(|| offered(m.info())),
        Event::MessageUpdate(m) => notice(m.info()).unwrap_or_else(|| file_update(m.info())),
        Event::Offline(offline) => TransportEvent::Offline(offline),
        Event::Raw(types::Event::Failed { request, code, .. }) => {
            TransportEvent::Failed(format!("{request:?}: {code}"))
        }
        Event::Raw(types::Event::Exited { .. }) => TransportEvent::Exited,
        // The downloads waiting for a failed upload fail on their own, which ends their sends.
        Event::Raw(types::Event::Upload { name, state }) => {
            let end = match state {
                types::model::UploadState::Ready { .. } => UploadEnd::Up,
                types::model::UploadState::Failed { detail } => UploadEnd::Failed(detail),
                types::model::UploadState::Deleted => UploadEnd::Deleted,
                // Only an expired or kept relay upload is released, and the host wants
                // nothing of it any more: its description is dropped here.
                types::model::UploadState::Released { .. } => return TransportEvent::Ignored,
            };
            TransportEvent::UploadEnded { name, end }
        }
        _ => TransportEvent::Ignored,
    }
}

/// A connection notice in a friend's chat: its ratchet re-sync state, or a message that did
/// not decrypt.
fn notice(info: &ChatMessage) -> Option<TransportEvent> {
    use simplex_client::types::model::ChatNotice;
    let ChatRef::Direct(friend) = info.chat else {
        return None;
    };
    match &info.body {
        MessageBody::Notice(ChatNotice::RatchetSync { status, .. }) => {
            let status = serde_json::to_value(status).ok()?;
            Some(TransportEvent::RatchetSync(
                friend,
                status.as_str()?.to_owned(),
            ))
        }
        MessageBody::Notice(ChatNotice::DecryptionError { .. }) => {
            Some(TransportEvent::Undecryptable(friend))
        }
        _ => None,
    }
}

/// The friend and file of a direct-chat file message.
fn direct_file(info: &ChatMessage) -> Option<(i64, &simplex_client::Media)> {
    let ChatRef::Direct(friend) = info.chat else {
        return None;
    };
    match &info.body {
        MessageBody::File(media) => Some((friend, media)),
        _ => None,
    }
}

/// A friend's new file message, while it is still offered.
fn offered(info: &ChatMessage) -> TransportEvent {
    match direct_file(info) {
        Some((friend, media)) if !info.mine() && media.state == FileState::Offered => {
            TransportEvent::FileOffered {
                friend,
                item: info.id,
                caption: media.caption.clone(),
                size: media.size,
            }
        }
        _ => TransportEvent::Ignored,
    }
}

/// A file message that changed: a receive or a send ended.
fn file_update(info: &ChatMessage) -> TransportEvent {
    let Some((friend, media)) = direct_file(info) else {
        return TransportEvent::Ignored;
    };
    let item = info.id;
    match (&media.state, info.mine()) {
        (FileState::Sent | FileState::Failed | FileState::Cancelled, true) => {
            TransportEvent::FileSendEnded {
                friend,
                caption: media.caption.clone(),
            }
        }
        (FileState::Received(path), false) => TransportEvent::FileArrived {
            friend,
            item,
            path: path.clone(),
        },
        (FileState::Failed | FileState::Cancelled, false) => {
            TransportEvent::FileFailed { friend, item }
        }
        _ => TransportEvent::Ignored,
    }
}
