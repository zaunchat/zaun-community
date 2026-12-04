//! The command table macro: one line per command generates the `Command` variant, its wire
//! name, its decoder and the [`Body`](super::Body) impl, so names cannot drift apart.

/// `commands! { "wire.name" => Variant(BodyType) -> ResponseType; … }`
macro_rules! commands {
    ($($name:literal => $variant:ident($body:ty) -> $resp:ty;)*) => {
        /// A decoded command body: one variant per command of §8 and §10.5.
        #[derive(Debug, Clone, PartialEq)]
        pub enum Command {
            $(
                #[doc = concat!("`", $name, "`")]
                $variant($body),
            )*
        }

        $(
            impl $crate::command::Body for $body {
                const NAME: &'static str = $name;
                type Response = $resp;
            }
        )*

        impl Command {
            /// Every command name, in specification order.
            pub const NAMES: &'static [&'static str] = &[$($name),*];

            /// The wire name (`type`).
            #[must_use]
            pub const fn name(&self) -> &'static str {
                match self {
                    $(Self::$variant(_) => $name,)*
                }
            }

            /// Runs the body's state-free checks (§12 limits, ranges, spec rules).
            ///
            /// # Errors
            /// The first violated rule.
            pub fn validate(&self) -> Result<(), BodyError> {
                match self {
                    $(Self::$variant(body) => $crate::command::Validate::validate(body),)*
                }
            }

            /// Calls `visitor` with the typed body (to send a command known only at run time).
            pub fn visit<V: $crate::command::BodyVisitor>(&self, visitor: V) -> V::Output {
                match self {
                    $(Self::$variant(body) => visitor.visit(body),)*
                }
            }

            /// Decodes a known command's body; `Ok(None)` for any other `type`.
            fn decode(type_: &str, body: &str) -> Result<Option<Self>, BodyError> {
                Ok(Some(match type_ {
                    $($name => Self::$variant($crate::command::check::decode(body)?),)*
                    _ => return Ok(None),
                }))
            }
        }
    };
}

pub(crate) use commands;
