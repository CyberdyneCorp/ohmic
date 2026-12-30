//! The voltage and current sources of the symbol editor.

use crate::device;
use crate::part::{Params, Part, Trouble};
use crate::value;

/// A function of time: the names of its values in the order of the netlist, and what is written
/// for one that is missing.
struct Shape {
    function: &'static str,
    values: &'static [(&'static str, &'static str)],
}

const fn shape(function: &'static str, values: &'static [(&'static str, &'static str)]) -> Shape {
    Shape { function, values }
}

/// The functions with nothing special about them.
fn waveform(variant: &str) -> Option<Shape> {
    Some(match variant {
        "SIN" => shape(
            "SIN",
            &[("dc", "0"), ("ampl", "0"), ("f", "0"), ("td", "0"), ("theta", "0"), ("phase", "0")],
        ),
        "PULSE" => shape(
            "PULSE",
            &[
                ("y1", "0"),
                ("y2", "0"),
                ("td", "0"),
                ("tr", "0"),
                ("tf", "0"),
                ("tw", "0"),
                ("per", "0"),
                ("np", "0"),
            ],
        ),
        "EXP" => shape(
            "EXP",
            &[("y1", "0"), ("y2", "0"), ("td1", "0"), ("tau1", "0"), ("td2", "0"), ("tau2", "0")],
        ),
        "AM" => shape(
            "AM",
            &[
                ("vo", "0"),
                ("vmo", "0"),
                ("vma", "0"),
                ("fm", "0"),
                ("fc", "0"),
                ("td", "0"),
                ("phasem", "0"),
                ("phasec", "0"),
            ],
        ),
        "SFFM" => {
            shape("SFFM", &[("vo", "0"), ("va", "0"), ("fm", "0"), ("mdi", "0"), ("fc", "0")])
        }
        _ => return None,
    })
}

/// The noises and random steps, whose values are always all there. A name without a value of
/// its own is a fixed number.
fn random(variant: &str) -> Option<Shape> {
    Some(match variant {
        "WHITENOISE" => shape("TRNOISE", &[("rms", "0"), ("dt", "0"), ("", "0 0 0 0 0")]),
        "PINKNOISE" => {
            shape("TRNOISE", &[("", "0"), ("dt", "0"), ("slope", "0"), ("rms", "0"), ("", "0 0 0")])
        }
        "BURSTNOISE" => {
            shape("TRNOISE", &[("", "0 0 0 0"), ("ampl", "0"), ("tcapt", "0"), ("temit", "0")])
        }
        "RANDUNIFORM" => shape(
            "TRRANDOM",
            &[("", "1"), ("ts", "0"), ("td", "0"), ("range", "1"), ("offset", "0")],
        ),
        "RANDGAUSSIAN" => shape(
            "TRRANDOM",
            &[("", "2"), ("ts", "0"), ("td", "0"), ("stddev", "1"), ("mean", "0")],
        ),
        "RANDEXP" => shape(
            "TRRANDOM",
            &[("", "3"), ("ts", "0"), ("td", "0"), ("mean", "1"), ("offset", "0")],
        ),
        "RANDPOISSON" => shape(
            "TRRANDOM",
            &[("", "4"), ("ts", "0"), ("td", "0"), ("lambda", "1"), ("offset", "0")],
        ),
        _ => return None,
    })
}

/// The line of a `V` or an `I` between two nodes.
pub(crate) fn line(
    part: &Part,
    device: &str,
    variant: &str,
    nodes: &[String],
    params: &mut Params,
) -> Result<String, Trouble> {
    let letter = if device == "V" { 'V' } else { 'I' };
    let head = format!("{} {}", part.named(letter), nodes.join(" "));
    if variant == "=" {
        let Some(law) = params.take(device) else {
            let message =
                format!("the source needs its law in the parameter `{}`", device.to_lowercase());
            return Err(Trouble::new(message));
        };
        return Ok(format!("{} {} {device}={law}", part.named('B'), nodes.join(" ")));
    }
    let small = small_signal(params);
    if matches!(variant, "" | "DC") {
        let value = params.take("dc").map_or_else(|| part.number(), Ok)?;
        // A symbol whose value shows its parameters, `${SIM.PARAMS}`, has no value.
        let direct = if value.contains('=') { String::new() } else { format!(" DC {value}") };
        return Ok(format!("{head}{direct}{small}"));
    }
    if let Some(shape) = random(variant) {
        let values = shape.values.iter().map(|(name, usual)| {
            params.take(name).filter(|_| !name.is_empty()).unwrap_or_else(|| (*usual).to_owned())
        });
        let values: Vec<String> = values.collect();
        return Ok(format!("{head} {}( {} ){small}", shape.function, values.join(" ")));
    }
    if variant == "PWL" {
        let Some(points) = params.take("pwl") else {
            return Err(Trouble::new("the source has no points, which the parameter `pwl` gives"));
        };
        let number = |word| value::in_netlist(word).unwrap_or_else(|| word.to_owned());
        let points: Vec<String> = points.split_whitespace().map(number).collect();
        return Ok(format!("{head} PWL( {} ){small}", points.join(" ")));
    }
    let Some(shape) = waveform(variant) else {
        let known = device::variants(device).join(", ");
        let message = format!("a source has no type `{variant}`");
        return Err(Trouble::new(message).with_help(format!("choose one of {known}")));
    };
    let given: Vec<Option<String>> =
        shape.values.iter().map(|(name, _)| params.take(name)).collect();
    let Some(last) = given.iter().rposition(Option::is_some) else {
        return Err(Trouble::new(format!("the source of the type `{variant}` has no parameters")));
    };
    let usual = shape.values.iter().map(|(_, usual)| (*usual).to_owned());
    let values: Vec<String> = given
        .iter()
        .cloned()
        .zip(usual)
        .take(last + 1)
        .map(|(value, usual)| value.unwrap_or(usual))
        .collect();
    let direct = if variant == "SIN" { format!(" DC {}", values[0]) } else { String::new() };
    Ok(format!("{head}{direct} {}( {} ){small}", shape.function, values.join(" ")))
}

/// ` AC 1 0`, if the source has a part in `.ac`.
fn small_signal(params: &mut Params) -> String {
    match (params.take("ac"), params.take("ph")) {
        (None, None) => String::new(),
        (size, phase) => {
            let size = size.unwrap_or_else(|| "0".to_owned());
            format!(" AC {size} {}", phase.unwrap_or_default()).trim_end().to_owned()
        }
    }
}
