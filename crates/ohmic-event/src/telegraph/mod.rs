//! Transmission lines: the lossless `T` and the lossy `O`.
//!
//! - `law` has the equations of a line at rest and for small signals.
//! - `kernel` has its responses to a pulse over time, and `bessel` the functions
//!   that these need.
//! - `track` remembers the waveforms at both ends, `tail` adds up what a lossy
//!   line still sends of older ones, and `memory` makes the numbers for the
//!   next step from both. It is one of the [timers](crate::timer).
//! - `device` puts these numbers into the equations of the circuit.

mod bessel;
mod device;
mod kernel;
mod law;
mod memory;
mod tail;
mod track;

use std::sync::Arc;

use ohmic_base::{DriveSlot, SimResult, Unknown};
use ohmic_device::{Layout, ModelCard, Options};

pub(crate) use device::Line;
use law::Telegraph;
pub(crate) use memory::Memory;

use crate::params::{Reader, device_error};

/// Numbers that a [`Memory`] sets for its [`Line`].
const DRIVES: usize = 5;

/// What a line is made of.
#[derive(Clone, Debug)]
pub enum LineLaw {
    /// `T`: no losses.
    Lossless {
        /// Characteristic impedance in ohms.
        impedance: f64,
        /// Delay from one end to the other in seconds.
        delay: f64,
    },
    /// `O`: a model of type `ltra`.
    Lossy(Arc<ModelCard>),
}

/// A `T` or `O` element.
#[derive(Clone, Debug)]
pub struct LineInstance {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// Two nodes at the first end, then two at the second.
    pub nodes: [Unknown; 4],
    /// What it is made of.
    pub law: LineLaw,
    /// `ic`: voltage and current at the first end, then at the second one, for
    /// `uic`.
    pub start: Option<[f64; 4]>,
    /// How many of these lines lie in parallel.
    pub copies: f64,
}

/// Parameters of `ltra` that steer the algorithms of ngspice.
const STEERING: [&str; 15] = [
    "rel",
    "abs",
    "steplimit",
    "nosteplimit",
    "nocontrol",
    "control",
    "lininterp",
    "quadinterp",
    "mixedinterp",
    "truncnr",
    "truncdontcut",
    "compactrel",
    "compactabs",
    "ltra",
    "level",
];

/// A finished line, with its memory if it needs one, and notes for the user.
pub(crate) type Built = (Line, Option<Memory>, Vec<String>);

/// Builds one line. `drive` creates a number that the memory sets.
pub(crate) fn build(
    instance: &LineInstance,
    layout: &mut dyn Layout,
    options: &Options,
    drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
) -> SimResult<Built> {
    let mut drive = drive;
    let (law, notes) = match &instance.law {
        LineLaw::Lossless { impedance, delay } => {
            let is_valid = |value: f64| value.is_finite() && value > 0.0;
            if !is_valid(*impedance) || !is_valid(*delay) {
                let message = format!(
                    "a line needs an impedance and a delay above zero, not {impedance} Ω and \
                     {delay} s"
                );
                return Err(device_error(&instance.name, message));
            }
            (Telegraph::lossless(*impedance, *delay), Vec::new())
        }
        LineLaw::Lossy(card) => read_model(&instance.name, card)?,
    };
    let has_sum = |[_, first, _, second]: [f64; 4]| (first + second).abs() > 1e-9 * first.abs();
    if law.blocks_even_current() && instance.start.is_some_and(has_sum) {
        let message = "the currents of `ic` must be opposite: what flows into one end of a line \
                       with `r` and without `g` flows out of the other when nothing changes";
        return Err(device_error(&instance.name, message));
    }
    let branches = ["i1", "i2"].map(|end| layout.branch(&format!("{}#{end}", instance.name)));
    let memory = law.is_reactive().then(|| {
        let slots = [(); DRIVES].map(|()| drive(layout));
        Memory::new(law, instance, branches, slots, options)
    });
    let line = Line::new(layout, instance, law, branches, memory.as_ref().map(Memory::slots));
    Ok((line, memory, notes))
}

/// Reads an `ltra` card.
fn read_model(name: &str, card: &ModelCard) -> SimResult<(Telegraph, Vec<String>)> {
    let mut reader = Reader::new(name, card);
    let length = reader.required("len")?;
    if length <= 0.0 {
        return reader.error(format!("`len` is {length}, but it must be greater than zero"));
    }
    let mut total = |name| match reader.number(name, 0.0)? {
        value if value >= 0.0 => Ok(value * length),
        value => reader.error(format!("`{name}` is {value}, but it must not be negative")),
    };
    let law = Telegraph {
        resistance: total("r")?,
        inductance: total("l")?,
        conductance: total("g")?,
        capacitance: total("c")?,
    };
    if !law.is_supported() {
        return reader.error(
            "a line needs `c` with `l`, `r` or both, or `r` and `g` alone. `g` can join any of \
             these",
        );
    }
    reader.ignore(&STEERING);
    Ok((law, reader.finish()?))
}

#[cfg(test)]
mod tests {
    use ohmic_device::CircuitLayout;

    use super::*;
    use crate::params::test_card;

    fn lossy(values: &[(&str, f64)], start: Option<[f64; 4]>) -> SimResult<Built> {
        let mut layout = CircuitLayout::new();
        let instance = LineInstance {
            name: "o1".to_owned(),
            nodes: [layout.node("a"), Unknown::GROUND, layout.node("b"), Unknown::GROUND],
            law: LineLaw::Lossy(Arc::new(test_card("ltra", values))),
            start,
            copies: 1.0,
        };
        build(&instance, &mut layout, &Options::default(), |layout| layout.drive())
    }

    #[test]
    fn cards_are_checked() {
        for (values, start, expected) in [
            (&[("r", 1.0), ("c", 1.0)][..], None, "`len` is missing"),
            (&[("r", 1.0), ("c", 1.0), ("len", 0.0)], None, "`len` is 0"),
            (&[("r", -1.0), ("c", 1.0), ("len", 1.0)], None, "`r` is -1"),
            (&[("r", 1.0), ("l", 1.0), ("len", 1.0)], None, "a line needs `c`"),
            (&[("l", 1.0), ("g", 1.0), ("len", 1.0)], None, "a line needs `c`"),
            (&[("c", 1.0), ("g", 1.0), ("len", 1.0)], None, "a line needs `c`"),
            (&[("c", 1.0), ("r", 1.0), ("len", 1.0), ("z0", 1.0)], None, "no parameter `z0`"),
            (&[("c", 1.0), ("r", 1.0), ("len", 1.0)], Some([1.0, 1.0, 0.0, 0.0]), "opposite"),
        ] {
            let message = lossy(values, start).err().map(|error| error.to_string());
            assert!(message.as_ref().is_some_and(|text| text.contains(expected)), "{message:?}");
        }
        let (_, memory, notes) = lossy(&[("r", 1.0), ("g", 1.0), ("len", 1.0)], None).unwrap();
        assert!(memory.is_none() && notes.is_empty());
        let values = [("r", 1.0), ("c", 1.0), ("len", 1.0), ("rel", 2.0)];
        let (_, memory, notes) = lossy(&values, Some([1.0, 1.0, 0.0, -1.0])).unwrap();
        assert!(memory.is_some());
        assert_eq!(notes, ["`rel` of the model `m` has no effect"]);
    }
}
