//! Bringing a node online: a new session, `Opened`, `session.hello`, and for a returning
//! member `sync.resume` from its persisted cursors.

use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::{Dialled, ExpectedHost, Response, Session, SessionConfig};
use zaun_community_protocol::ids::{Challenge, RequestId};

use crate::Result;
use crate::simulation::harness::Sim;

impl Sim {
    /// Opens node `i`'s connection with a fresh session for `config` and completes the hello.
    /// Returns the verified challenge.
    ///
    /// # Errors
    /// When the hello cannot be sent or the welcome does not verify.
    pub fn connect(&mut self, i: usize, mut config: SessionConfig) -> Result<Challenge> {
        config.text_budget = self.budget;
        // The simulated transport is an in-process link: no address was dialled.
        if config.dialled == Dialled::Unknown {
            config.dialled = Dialled::Local;
        }
        let mut session = Session::new(config);
        session.hello(self.now())?;
        self.nodes[i].session = Some(session);
        self.input(Inbound::Opened(self.nodes[i].tref.clone()));
        self.mark(i);
        self.pump();
        self.nodes[i]
            .session
            .as_ref()
            .and_then(Session::host_challenge)
            .ok_or_else(|| format!("node {i}: welcome did not verify").into())
    }

    /// A returning member: reconnects with its binding and cursors and resumes (§6.3), then
    /// runs until quiet. The session stays online.
    ///
    /// # Errors
    /// When the hello fails.
    pub fn reconnect(&mut self, i: usize) -> Result<()> {
        let mut config =
            SessionConfig::new(ExpectedHost::Key(self.host_key.clone()), self.community);
        config.binding = self.nodes[i].binding;
        config.dialled = Dialled::Local;
        config.text_budget = self.budget;
        let mut session = Session::new(config);
        session.cursors_mut().set_member(self.nodes[i].member_seq);
        if let Some(general) = self.general {
            session
                .cursors_mut()
                .set_channel(general, self.nodes[i].channel_seq);
        }
        session.hello(self.now())?;
        let node = &mut self.nodes[i];
        node.session = Some(session);
        node.resume_on_welcome = true;
        self.input(Inbound::Opened(node_tref(self, i)));
        self.mark(i);
        self.pump();
        Ok(())
    }

    /// Takes node `i` offline, keeping its cursors.
    pub fn disconnect(&mut self, i: usize) {
        let general = self.general;
        self.nodes[i].go_offline(general);
    }

    /// Removes and returns node `i`'s response to `rid`.
    ///
    /// # Errors
    /// When there is none or it is an error.
    pub fn response(&mut self, i: usize, rid: RequestId) -> Result<Response> {
        let list = &mut self.nodes[i].responses;
        let at = list
            .iter()
            .position(|r| r.request_id == rid)
            .ok_or_else(|| format!("node {i}: no response"))?;
        let r = list.remove(at);
        if let Err(e) = &r.result {
            return Err(format!("node {i}: {} failed: {:?}", r.kind, e.code).into());
        }
        Ok(r)
    }
}

fn node_tref(sim: &Sim, i: usize) -> zaun_community_engine::transport::TransportRef {
    sim.nodes[i].tref.clone()
}
