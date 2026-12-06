//! Descriptor and delegation validity (specification §4.3). Pure: the verifier's stored
//! state and `now_ms` are parameters, and the updated state is returned.

mod descriptor;
mod pair;
mod rollback;

pub use descriptor::{AcceptedState, CLOCK_SKEW_MS, ValidDescriptor, validate_descriptor};
pub use pair::{ValidPair, delegation_expired, validate_pair};
