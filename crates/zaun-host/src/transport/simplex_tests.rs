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
