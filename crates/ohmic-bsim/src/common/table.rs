//! Tables of the parameters of a card.

/// Makes three types from two lists of parameters, whose fields have the names
/// that a card uses:
///
/// - `Scales` holds the first list with the dependences on the size,
/// - `Sized` holds the values of the first list for one size,
/// - `Plain` holds the second list.
///
/// A default may be a number, or refer to a parameter above it and to the
/// arguments after `given`. The first list refers to the second one by the name
/// after `scaled`.
macro_rules! parameter_table {
    (
        given ($($given:ident: $type:ty),*);
        plain { $( $plain:ident = $plain_default:expr; )* }
        scaled ($table:ident) { $( $scaled:ident = $scaled_default:expr; )* }
    ) => {
        /// The parameters that do not depend on the size, as the card gives them.
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Plain { $( pub(super) $plain: f64, )* }

        /// The other parameters with their dependences on the size.
        #[derive(Clone, Debug)]
        pub(super) struct Scales { $( pub(super) $scaled: $crate::common::Scaled, )* }

        /// Their values for one size.
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Sized { $( pub(super) $scaled: f64, )* }

        impl Plain {
            /// Reads all of them.
            pub(super) fn read(
                reader: &mut ohmic_models::kit::Reader<'_>
                $(, $given: $type)*
            ) -> ohmic_base::SimResult<Self> {
                // Not every table refers to all of them.
                let _ = ($( &$given, )*);
                $( let $plain = reader.or(&[stringify!($plain)], $plain_default)?; )*
                Ok(Self { $( $plain, )* })
            }
        }

        impl Scales {
            /// Reads all of them.
            pub(super) fn read(
                reader: &mut ohmic_models::kit::Reader<'_>
                $(, $given: $type)*,
                $table: &Plain,
            ) -> ohmic_base::SimResult<Self> {
                let _ = ($table, $( &$given, )*);
                $(
                    let $scaled = $crate::common::Scaled::read_like(
                        reader,
                        [
                            stringify!($scaled),
                            concat!("l", stringify!($scaled)),
                            concat!("w", stringify!($scaled)),
                            concat!("p", stringify!($scaled)),
                        ],
                        $crate::common::Scaled::from($scaled_default),
                    )?;
                )*
                Ok(Self { $( $scaled, )* })
            }

            /// Their values for one size.
            pub(super) fn at(&self, size: $crate::common::InverseSize) -> Sized {
                Sized { $( $scaled: self.$scaled.at(size), )* }
            }
        }
    };
}
pub(crate) use parameter_table;
