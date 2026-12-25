//! Checks on the options that the numerical methods rely on.

use ohmic_base::{SimError, SimResult};
use ohmic_device::Options;

/// Highest order for which backward differentiation is stable.
const HIGHEST_ORDER: u32 = 6;

/// Rejects options for which a tolerance or limit would lose its meaning.
pub(crate) fn validate(options: &Options) -> SimResult<()> {
    let positive = [
        ("reltol", options.reltol),
        ("abstol", options.abstol),
        ("vntol", options.vntol),
        ("chgtol", options.chgtol),
        ("trtol", options.trtol),
        ("temp", options.temperature),
        ("tnom", options.nominal_temperature),
    ];
    for (name, value) in positive {
        if !(value.is_finite() && value > 0.0) {
            return reject(format!("option `{name}` must be positive, not {value}"));
        }
    }
    if options.reltol >= 1.0 {
        return reject(format!("option `reltol` must be below 1, not {}", options.reltol));
    }
    if !(options.gmin.is_finite() && options.gmin >= 0.0) {
        return reject(format!("option `gmin` must not be negative, but is {}", options.gmin));
    }
    for (name, limit) in [("itl1", options.itl1), ("itl2", options.itl2), ("itl4", options.itl4)] {
        // One iteration computes a solution and a second one confirms it.
        if limit < 2 {
            return reject(format!("option `{name}` must be at least 2, not {limit}"));
        }
    }
    if !(1..=HIGHEST_ORDER).contains(&options.max_order) {
        return reject(format!(
            "option `maxord` must be from 1 to {HIGHEST_ORDER}, not {}",
            options.max_order
        ));
    }
    Ok(())
}

fn reject(message: String) -> SimResult<()> {
    Err(SimError::Request(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_pass_and_bad_values_are_named() {
        assert!(validate(&Options::default()).is_ok());
        type Change = fn(&mut Options);
        let cases: [(&str, Change); 6] = [
            ("reltol", |o| o.reltol = 0.0),
            ("reltol", |o| o.reltol = 1.0),
            ("chgtol", |o| o.chgtol = f64::NAN),
            ("gmin", |o| o.gmin = -1.0),
            ("itl4", |o| o.itl4 = 1),
            ("maxord", |o| o.max_order = 7),
        ];
        for (name, change) in cases {
            let mut options = Options::default();
            change(&mut options);
            let message = validate(&options).unwrap_err().to_string();
            assert!(message.contains(name), "{message}");
        }
    }
}
