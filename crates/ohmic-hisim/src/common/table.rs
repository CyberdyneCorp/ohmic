//! Tables of the parameters of a card.

/// Makes three types from two lists of parameters, whose fields have the names
/// that a card uses:
///
/// - `Scales` holds the first list with the dependences on the size,
/// - `Sized` holds the values of the first list for one size,
/// - `Plain` holds the second list.
///
/// A default may be a number, or refer to the argument after `given`.
macro_rules! parameter_table {
    (
        given ($given:ident: $type:ty);
        plain { $( $plain:ident = $plain_default:expr; )* }
        scaled { $( $scaled:ident = $scaled_default:expr; )* }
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
                reader: &mut ohmic_models::kit::Reader<'_>,
                $given: $type,
            ) -> ohmic_base::SimResult<Self> {
                Ok(Self { $( $plain: reader.or(&[stringify!($plain)], $plain_default)?, )* })
            }
        }

        impl Scales {
            /// Reads all of them.
            pub(super) fn read(
                reader: &mut ohmic_models::kit::Reader<'_>,
                $given: $type,
            ) -> ohmic_base::SimResult<Self> {
                Ok(Self { $(
                    $scaled: $crate::common::Scaled::read(
                        reader,
                        [
                            stringify!($scaled),
                            concat!("l", stringify!($scaled)),
                            concat!("w", stringify!($scaled)),
                            concat!("p", stringify!($scaled)),
                        ],
                        $scaled_default,
                    )?,
                )* })
            }

            /// Their values for one size.
            pub(super) fn at(&self, size: $crate::common::InverseSize) -> Sized {
                Sized { $( $scaled: self.$scaled.at(size), )* }
            }
        }
    };
}
pub(crate) use parameter_table;
