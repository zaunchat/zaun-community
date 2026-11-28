//! The event table macro: one line per event generates the `Event` variant, its wire name,
//! its streams and its decoder.

/// `events! { "wire.name" => Variant(BodyType) [Stream, …]; … }`
macro_rules! events {
    ($($name:literal => $variant:ident($body:ty) [$($stream:ident),+];)*) => {
        /// A decoded event body: one variant per event of the §9.2 catalogue.
        #[derive(Debug, Clone, PartialEq)]
        pub enum Event {
            $(
                #[doc = concat!("`", $name, "`")]
                $variant($body),
            )*
        }

        impl Event {
            /// Every event name, in catalogue order.
            pub const NAMES: &'static [&'static str] = &[$($name),*];

            /// The wire name (`type`).
            #[must_use]
            pub const fn name(&self) -> &'static str {
                match self {
                    $(Self::$variant(_) => $name,)*
                }
            }

            /// The streams the event travels on (§9.2), primary first.
            #[must_use]
            pub const fn streams(&self) -> &'static [Stream] {
                match self {
                    $(Self::$variant(_) => &[$(Stream::$stream),+],)*
                }
            }

            /// The streams of the event named `type_`, or `None` if unknown.
            #[must_use]
            pub fn streams_of(type_: &str) -> Option<&'static [Stream]> {
                match type_ {
                    $($name => Some(&[$(Stream::$stream),+]),)*
                    _ => None,
                }
            }

            /// Decodes a known event's body; `Ok(None)` for any other `type`.
            fn decode(type_: &str, body: &str) -> Result<Option<Self>, BodyError> {
                Ok(Some(match type_ {
                    $($name => Self::$variant(crate::command::check::decode(body)?),)*
                    _ => return Ok(None),
                }))
            }
        }

        /// Serialises the event **body** only (the envelope's `body`); the wire name is
        /// [`Event::name`] and goes in the envelope's `type`.
        impl serde::Serialize for Event {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                match self {
                    $(Self::$variant(b) => b.serialize(s),)*
                }
            }
        }
    };
}

pub(crate) use events;
