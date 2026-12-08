//! The interaction as 0.3.0 and 0.4.0 have it: its members (the invoker's and the resolved
//! ones) without the custom status 0.5.0 added. Everything else is the 0.5.0 Rust type.

use wasmtime::component::{ComponentType, Lower};

use super::shapes::{Member, member};
use crate::bindings::zaun::bot::types::{
    self as t, Attachment, Channel, CommandKind, Message, ModalValue, ReceivedOption, Role,
};

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct Resolved {
    members: Vec<Member>,
    roles: Vec<Role>,
    channels: Vec<Channel>,
    messages: Vec<Message>,
    attachments: Vec<Attachment>,
}

fn resolved(r: t::Resolved) -> Resolved {
    Resolved {
        members: r.members.into_iter().map(member).collect(),
        roles: r.roles,
        channels: r.channels,
        messages: r.messages,
        attachments: r.attachments,
    }
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct CommandData {
    #[component(name = "command-id")]
    command_id: String,
    name: String,
    kind: CommandKind,
    group: Option<String>,
    #[component(name = "sub-command")]
    sub_command: Option<String>,
    options: Vec<ReceivedOption>,
    resolved: Resolved,
    #[component(name = "target-id")]
    target_id: Option<String>,
}

fn command(c: t::CommandData) -> CommandData {
    CommandData {
        command_id: c.command_id,
        name: c.name,
        kind: c.kind,
        group: c.group,
        sub_command: c.sub_command,
        options: c.options,
        resolved: resolved(c.resolved),
        target_id: c.target_id,
    }
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct ComponentData {
    #[component(name = "custom-id")]
    custom_id: String,
    #[component(name = "component-type")]
    component_type: u8,
    values: Vec<String>,
    resolved: Resolved,
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct ModalData {
    #[component(name = "custom-id")]
    custom_id: String,
    components: Vec<ModalValue>,
    resolved: Resolved,
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(variant)]
pub(crate) enum InteractionData {
    #[component(name = "command")]
    Command(CommandData),
    #[component(name = "component")]
    Component(ComponentData),
    #[component(name = "autocomplete")]
    Autocomplete(CommandData),
    #[component(name = "modal-submit")]
    ModalSubmit(ModalData),
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct Interaction {
    #[component(name = "interaction-id")]
    interaction_id: String,
    #[component(name = "bot-id")]
    bot_id: String,
    #[component(name = "channel-id")]
    channel_id: String,
    member: Member,
    #[component(name = "app-permissions")]
    app_permissions: u64,
    locale: Option<String>,
    message: Option<Message>,
    data: InteractionData,
    #[component(name = "created-at")]
    created_at: u64,
}

pub(crate) fn interaction(i: t::Interaction) -> Interaction {
    let data = match i.data {
        t::InteractionData::Command(c) => InteractionData::Command(command(c)),
        t::InteractionData::Autocomplete(c) => InteractionData::Autocomplete(command(c)),
        t::InteractionData::Component(c) => InteractionData::Component(ComponentData {
            custom_id: c.custom_id,
            component_type: c.component_type,
            values: c.values,
            resolved: resolved(c.resolved),
        }),
        t::InteractionData::ModalSubmit(m) => InteractionData::ModalSubmit(ModalData {
            custom_id: m.custom_id,
            components: m.components,
            resolved: resolved(m.resolved),
        }),
    };
    Interaction {
        interaction_id: i.interaction_id,
        bot_id: i.bot_id,
        channel_id: i.channel_id,
        member: member(i.member),
        app_permissions: i.app_permissions,
        locale: i.locale,
        message: i.message,
        data,
        created_at: i.created_at,
    }
}
