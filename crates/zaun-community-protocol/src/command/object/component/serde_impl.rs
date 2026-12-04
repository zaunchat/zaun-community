//! JSON for [`Component`]: an object whose numeric `type` selects the kind (Discord's form).

use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use super::Component;

impl Serialize for Component {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let inner = match self {
            Self::ActionRow(c) => serde_json::to_value(c),
            Self::Button(c) => serde_json::to_value(c),
            Self::StringSelect(c) => serde_json::to_value(c),
            Self::TextInput(c) => serde_json::to_value(c),
            Self::UserSelect(c)
            | Self::RoleSelect(c)
            | Self::MentionableSelect(c)
            | Self::ChannelSelect(c) => serde_json::to_value(c),
            Self::Section(c) => serde_json::to_value(c),
            Self::TextDisplay(c) => serde_json::to_value(c),
            Self::Thumbnail(c) => serde_json::to_value(c),
            Self::MediaGallery(c) => serde_json::to_value(c),
            Self::File(c) => serde_json::to_value(c),
            Self::Separator(c) => serde_json::to_value(c),
            Self::Container(c) => serde_json::to_value(c),
            Self::Label(c) => serde_json::to_value(c),
            Self::FileUpload(c) => serde_json::to_value(c),
            Self::RadioGroup(c) => serde_json::to_value(c),
            Self::CheckboxGroup(c) => serde_json::to_value(c),
            Self::Checkbox(c) => serde_json::to_value(c),
        }
        .map_err(S::Error::custom)?;
        let Value::Object(fields) = inner else {
            return Err(S::Error::custom("a component is an object"));
        };
        let mut out = Map::with_capacity(fields.len() + 1);
        out.insert("type".to_owned(), Value::from(self.kind()));
        out.extend(fields);
        out.serialize(s)
    }
}

fn kind<T: DeserializeOwned, E: serde::de::Error>(value: Value) -> Result<T, E> {
    serde_json::from_value(value).map_err(E::custom)
}

impl<'de> Deserialize<'de> for Component {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut value = Value::deserialize(d)?;
        let Some(fields) = value.as_object_mut() else {
            return Err(D::Error::custom("a component is an object"));
        };
        let type_ = fields
            .remove("type")
            .and_then(|t| t.as_u64())
            .ok_or_else(|| D::Error::custom("a component needs a numeric type"))?;
        Ok(match type_ {
            1 => Self::ActionRow(kind(value)?),
            2 => Self::Button(kind(value)?),
            3 => Self::StringSelect(kind(value)?),
            4 => Self::TextInput(kind(value)?),
            5 => Self::UserSelect(kind(value)?),
            6 => Self::RoleSelect(kind(value)?),
            7 => Self::MentionableSelect(kind(value)?),
            8 => Self::ChannelSelect(kind(value)?),
            9 => Self::Section(kind(value)?),
            10 => Self::TextDisplay(kind(value)?),
            11 => Self::Thumbnail(kind(value)?),
            12 => Self::MediaGallery(kind(value)?),
            13 => Self::File(kind(value)?),
            14 => Self::Separator(kind(value)?),
            17 => Self::Container(kind(value)?),
            18 => Self::Label(kind(value)?),
            19 => Self::FileUpload(kind(value)?),
            21 => Self::RadioGroup(kind(value)?),
            22 => Self::CheckboxGroup(kind(value)?),
            23 => Self::Checkbox(kind(value)?),
            other => {
                return Err(D::Error::custom(format!(
                    "unsupported component type {other}"
                )));
            }
        })
    }
}
