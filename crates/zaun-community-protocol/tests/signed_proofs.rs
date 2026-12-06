//! Member key registrations (§4.4) and host session proofs (§4.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "signed_fixtures.rs"]
mod fixtures;

use fixtures::*;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::{Challenge, CommunityId, HostId, Nonce};
use zaun_community_protocol::signed::{
    HostSessionProof, MemberKeyRegistration, Purpose, RegistrationError, RegistrationExpectation,
    SessionProofError, SignedError, SignedObject, ValidPair, validate_pair,
};

fn expectation() -> RegistrationExpectation {
    RegistrationExpectation {
        purpose: Purpose::JoinByInvitation,
        community_id: genesis_community(),
        host_id: crypto::host_id(&key(HOST).public_key()),
        host_challenge: Challenge::from_bytes([0xc3; 32]),
    }
}

#[test]
fn member_key_registration_checks() {
    let member = key(MEMBER).public_key();
    let json = registration([0xc3; 32])
        .sign(&key(MEMBER))
        .unwrap()
        .to_json();
    let ok = MemberKeyRegistration::verify_for_host(&json, &member, &expectation(), 1).unwrap();
    assert_eq!(ok.object().member_public_key, member);

    let mismatches = [
        (
            RegistrationExpectation {
                purpose: Purpose::CreateCommunity,
                ..expectation()
            },
            RegistrationError::Purpose,
        ),
        (
            RegistrationExpectation {
                community_id: CommunityId::from_bytes([1; 32]),
                ..expectation()
            },
            RegistrationError::Community,
        ),
        (
            RegistrationExpectation {
                host_id: HostId::from_bytes([1; 32]),
                ..expectation()
            },
            RegistrationError::Host,
        ),
        (
            RegistrationExpectation {
                host_challenge: Challenge::from_bytes([1; 32]),
                ..expectation()
            },
            RegistrationError::Challenge,
        ),
    ];
    for (expected, error) in mismatches {
        assert_eq!(
            MemberKeyRegistration::verify_for_host(&json, &member, &expected, 1).map(drop),
            Err(error)
        );
    }

    // The command names another key than the signer: the signature fails first.
    let other = key(HOST).public_key();
    let r = MemberKeyRegistration::verify_for_host(&json, &other, &expectation(), 1);
    assert!(matches!(
        r,
        Err(RegistrationError::Signed(SignedError::Signature(_)))
    ));

    // Signed by the command's key but registering another key.
    let mut foreign = registration([0xc3; 32]);
    foreign.member_public_key = other.clone();
    let json = foreign.sign(&key(MEMBER)).unwrap().to_json();
    let r = MemberKeyRegistration::verify_for_host(&json, &member, &expectation(), 1);
    assert_eq!(r.map(drop), Err(RegistrationError::MemberKey));
}

fn valid_pair(epoch: u64) -> ValidPair {
    let delegation = delegation(genesis_community(), epoch);
    let descriptor = descriptor(ROOT0, 1, vec![], Some(&delegation));
    let d = descriptor.sign(&key(ROOT0)).unwrap().to_json();
    let g = delegation.sign(&key(ROOT0)).unwrap().to_json();
    validate_pair(&genesis_community(), &d, &g, &[], None, NOW).unwrap()
}

#[test]
fn host_session_proof_checks() {
    let host = key(HOST);
    let host_pk = host.public_key();
    let nonce = Nonce::from_bytes([0xb2; 32]);
    let pair = valid_pair(1);

    let unbound = session_proof([0xb2; 32], None)
        .sign(&host)
        .unwrap()
        .to_json();
    assert!(HostSessionProof::verify_for_client(&unbound, &host_pk, &nonce, None).is_ok());
    let r =
        HostSessionProof::verify_for_client(&unbound, &host_pk, &Nonce::from_bytes([0; 32]), None);
    assert_eq!(r.map(drop), Err(SessionProofError::Nonce));

    let bound = session_proof([0xb2; 32], Some((genesis_community(), 1)))
        .sign(&host)
        .unwrap()
        .to_json();
    assert!(HostSessionProof::verify_for_client(&bound, &host_pk, &nonce, Some(&pair)).is_ok());
    let r = HostSessionProof::verify_for_client(&bound, &host_pk, &nonce, None);
    assert_eq!(r.map(drop), Err(SessionProofError::MissingPair));
    let r = HostSessionProof::verify_for_client(&bound, &host_pk, &nonce, Some(&valid_pair(2)));
    assert_eq!(r.map(drop), Err(SessionProofError::PairMismatch));

    // §4.5: fields 5 and 6 come together, on encode and on decode.
    let mut half = session_proof([0xb2; 32], Some((genesis_community(), 1)));
    half.delegation_epoch = None;
    assert!(half.clone().sign(&host).is_err());
    let mut other_half = session_proof([0xb2; 32], None);
    other_half.delegation_epoch = Some(1);
    assert!(other_half.sign(&host).is_err());
    // The same half proof, encoded by hand and signed by the host: it does not decode.
    let mut bytes = session_proof([0xb2; 32], None).to_bytes().unwrap();
    let mut community = vec![0x01];
    community.extend_from_slice(genesis_community().as_bytes());
    bytes.splice(97..98, community);
    let sig = crypto::sign(&host, crypto::Context::HostSession, &bytes).unwrap();
    let half = zaun_community_protocol::json::SignedJson {
        bytes,
        sig: sig.as_bytes().to_vec(),
    };
    let r = HostSessionProof::verify_for_client(&half, &host_pk, &nonce, Some(&pair));
    assert!(matches!(
        r,
        Err(SessionProofError::Signed(SignedError::Decode(_)))
    ));

    let mut wrong_id = session_proof([0xb2; 32], None);
    wrong_id.host_id = HostId::from_bytes([3; 32]);
    let wrong_id = wrong_id.sign(&host).unwrap().to_json();
    let r = HostSessionProof::verify_for_client(&wrong_id, &host_pk, &nonce, None);
    assert_eq!(r.map(drop), Err(SessionProofError::HostId));

    // Signed by a key other than the presented host key.
    let forged = session_proof([0xb2; 32], None)
        .sign(&key(ROOT0))
        .unwrap()
        .to_json();
    let r = HostSessionProof::verify_for_client(&forged, &host_pk, &nonce, None);
    assert!(matches!(
        r,
        Err(SessionProofError::Signed(SignedError::Signature(_)))
    ));
}
