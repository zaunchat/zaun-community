//! Sending response envelopes on a connection.

use zaun_community_protocol::envelope::ResponseEnvelope;

use crate::Engine;
use crate::pipeline::apply::frame;
use crate::transport::{Effects, Outbound, TransportRef};

impl Engine {
    /// Frames `response` and sends it, counting it against a bound member's window.
    pub(crate) fn respond(
        &mut self,
        tref: &TransportRef,
        response: &ResponseEnvelope,
        out: &mut Effects,
    ) {
        match serde_json::to_string(response) {
            Ok(json) => self.send_json(tref, &json, out),
            Err(e) => self.note(format!("serialise response: {e}")),
        }
    }

    /// Frames a response envelope's JSON text and sends it.
    pub(crate) fn send_json(&mut self, tref: &TransportRef, json: &str, out: &mut Effects) {
        let messages = frame(json, self.host.text_budget);
        let now = self.clock.now_ms();
        // No content without post-quantum (ADR-0017): what would go now is dropped, and the
        // client asks again (its request ids, its cursors) once post-quantum is back.
        if self.conns.get(tref).is_some_and(|c| !c.quantum_safe()) {
            return;
        }
        if let Some(conn) = self.conns.get_mut(tref)
            && conn.binding.is_some()
        {
            conn.flow.record(
                u32::try_from(messages.len()).unwrap_or(u32::MAX),
                None,
                Vec::new(),
                now,
            );
        }
        out.send.extend(messages.into_iter().map(|text| Outbound {
            to: tref.clone(),
            text,
        }));
    }
}
