//! Arithmetic of whole numbers, which have 32 bits and wrap around.

/// Rounds to the nearest whole number, and halves away from zero. Values that do
/// not fit become the nearest one that does.
#[must_use]
pub fn round(value: f64) -> i32 {
    value.round() as i32
}

/// `a ** b` of two whole numbers. A negative exponent leaves only the powers of 1
/// and -1, and nothing for 0.
#[must_use]
pub fn power(base: i32, exponent: i32) -> Option<i32> {
    match u32::try_from(exponent) {
        Ok(exponent) => Some(base.wrapping_pow(exponent)),
        Err(_) => match base {
            0 => None,
            1 => Some(1),
            -1 => Some(if exponent % 2 == 0 { 1 } else { -1 }),
            _ => Some(0),
        },
    }
}

/// Moves bits by a number of places, which is not negative in valid models. All
/// bits are gone after 32 places.
#[must_use]
pub fn shift_left(value: i32, places: i32) -> i32 {
    value.checked_shl(places.cast_unsigned()).unwrap_or(0)
}

/// Moves bits to the right and fills up with zeros.
#[must_use]
pub fn shift_right(value: i32, places: i32) -> i32 {
    value.cast_unsigned().checked_shr(places.cast_unsigned()).unwrap_or(0).cast_signed()
}

/// Moves bits to the right and fills up with the sign.
#[must_use]
pub fn shift_right_signed(value: i32, places: i32) -> i32 {
    value.checked_shr(places.cast_unsigned()).unwrap_or(if value < 0 { -1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_follow_the_standard() {
        assert_eq!([round(35.7), round(35.2), round(-1.5), round(1.5)], [36, 35, -2, 2]);
        assert_eq!(
            [power(2, 10), power(-1, -3), power(2, -1), power(0, -1)],
            [Some(1024), Some(-1), Some(0), None]
        );
        assert_eq!([shift_left(1, 4), shift_left(1, 32)], [16, 0]);
        assert_eq!([shift_right(-1, 28), shift_right_signed(-16, 2)], [15, -4]);
        assert_eq!(shift_right_signed(-16, 40), -1);
    }
}
