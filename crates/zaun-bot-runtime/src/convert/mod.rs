//! Translation between the `zaun:bot` WIT types and the protocol's JSON (specification §8.5,
//! §8.13, §8.14). Outgoing values become command bodies; incoming events and interactions
//! become WIT values. Incoming JSON is read leniently: a missing field takes its default,
//! because the host already validated it.

mod json;

pub(crate) mod inbound;
pub(crate) mod outbound;

pub(crate) use json::{Obj, Read, kind_in, kind_out};
