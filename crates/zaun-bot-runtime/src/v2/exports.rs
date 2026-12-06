//! Calling a 0.2.0 bot's exports: the same functions as 0.3.0, with the records that hold a
//! channel in their 0.2.0 shape.

use wasmtime::Store;
use wasmtime::component::{Component, Instance, Linker, TypedFunc};

use super::shapes;
use crate::bindings::zaun::bot::types::{Choice, Event, Interaction, Registration};
use crate::bindings::zaun::bot::voice::VoiceEvent;
use crate::state::State;

type Config = Vec<(String, String)>;

/// A 0.2.0 bot's exports.
pub(crate) struct Exports {
    init: TypedFunc<(Config,), (Registration,)>,
    on_config_change: TypedFunc<(Config,), ()>,
    on_event: TypedFunc<(shapes::Event,), ()>,
    on_interaction: TypedFunc<(shapes::Interaction,), ()>,
    on_autocomplete: TypedFunc<(shapes::Interaction,), (Vec<Choice>,)>,
    on_timer: TypedFunc<(u64, String), ()>,
    on_voice_event: TypedFunc<(VoiceEvent,), ()>,
}

impl Exports {
    /// Instantiates `component` and looks up its exports, checking their types.
    pub(crate) fn instantiate(
        store: &mut Store<State>,
        component: &Component,
        linker: &Linker<State>,
    ) -> wasmtime::Result<Self> {
        let instance: Instance = linker.instantiate(&mut *store, component)?;
        Ok(Self {
            init: instance.get_typed_func(&mut *store, "init")?,
            on_config_change: instance.get_typed_func(&mut *store, "on-config-change")?,
            on_event: instance.get_typed_func(&mut *store, "on-event")?,
            on_interaction: instance.get_typed_func(&mut *store, "on-interaction")?,
            on_autocomplete: instance.get_typed_func(&mut *store, "on-autocomplete")?,
            on_timer: instance.get_typed_func(&mut *store, "on-timer")?,
            on_voice_event: instance.get_typed_func(&mut *store, "on-voice-event")?,
        })
    }

    pub(crate) fn init(
        &self,
        store: &mut Store<State>,
        config: &[(String, String)],
    ) -> wasmtime::Result<Registration> {
        Ok(self.init.call(store, (config.to_vec(),))?.0)
    }

    pub(crate) fn on_config_change(
        &self,
        store: &mut Store<State>,
        config: &[(String, String)],
    ) -> wasmtime::Result<()> {
        self.on_config_change.call(store, (config.to_vec(),))
    }

    pub(crate) fn on_event(&self, store: &mut Store<State>, e: &Event) -> wasmtime::Result<()> {
        self.on_event.call(store, (shapes::event(e.clone()),))
    }

    pub(crate) fn on_interaction(
        &self,
        store: &mut Store<State>,
        i: &Interaction,
    ) -> wasmtime::Result<()> {
        self.on_interaction
            .call(store, (shapes::interaction(i.clone()),))
    }

    pub(crate) fn on_autocomplete(
        &self,
        store: &mut Store<State>,
        i: &Interaction,
    ) -> wasmtime::Result<Vec<Choice>> {
        Ok(self
            .on_autocomplete
            .call(store, (shapes::interaction(i.clone()),))?
            .0)
    }

    pub(crate) fn on_timer(
        &self,
        store: &mut Store<State>,
        id: u64,
        tag: &str,
    ) -> wasmtime::Result<()> {
        self.on_timer.call(store, (id, tag.to_owned()))
    }

    pub(crate) fn on_voice_event(
        &self,
        store: &mut Store<State>,
        e: &VoiceEvent,
    ) -> wasmtime::Result<()> {
        self.on_voice_event.call(store, (e.clone(),))
    }
}
