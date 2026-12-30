//! Pins of digital chips from IBIS files, as buffers of Ohmic with a signal of their own.

use std::fmt::Write;

use crate::part::{Libraries, Lines, Params, Part, Trouble};
use crate::sheet::field;
use crate::value;

const NODES: &[&str] = &["GND", "IN/OUT"];
/// Those of a pair, whose second pin does the opposite.
const PAIR: &[&str] = &["GND", "+", "-"];
/// Most edges of one signal.
const MOST_EDGES: usize = 100_000;

/// What the pin does.
#[derive(Debug, PartialEq, Eq)]
enum Drive {
    /// Nothing: it receives, or its output is off.
    Off,
    /// The values of a `PWL` source, or one constant.
    Signal(String),
}

pub(crate) fn lines(
    part: &Part,
    library: &str,
    component: &str,
    libraries: &mut dyn Libraries,
) -> Result<Lines, Trouble> {
    let get = |name: &str| field(&part.fields, name);
    let is_yes = |name: &str| get(name).is_some_and(|value| !matches!(value, "0" | "no" | "false"));
    let is_pair = is_yes("Sim.Ibis.Diff") || is_yes("Ibis_Diff");
    let Some(pin) = get("Sim.Ibis.Pin") else {
        return Err(Trouble::new(format!("the symbol names no pin of the chip `{component}`")));
    };
    let mut params = params(part);
    let drive = drive(get("Sim.Type").unwrap_or_default(), &mut params)?;
    let corner = corner(&mut params)?;
    params.finish()?;
    let (path, text) = libraries.library(library)?;
    let mut lines = Lines::default();
    let (model_nodes, key) = if is_pair { (PAIR, "pair") } else { (NODES, "pin") };
    let nodes = part.nodes(model_nodes, model_nodes.len(), &mut lines)?;
    let name = &part.reference;
    let mut element = format!("{} NC-{name}-VCC {}", part.named('B'), nodes.join(" "));
    let model = get("Sim.Ibis.Model");
    let kind = model.and_then(|model| kind_of(&text, model)).unwrap_or_default();
    let can_receive = kind.starts_with("i/o");
    let has_enable = kind.starts_with("3-state") || kind.starts_with("i/o");
    let mut add = |what: &str, value: &str| {
        let node = format!("__{name}_{what}");
        lines.lines.push(format!("V__{name}_{what} {node} 0 {value}"));
        let _ = write!(element, " {node}");
    };
    if let Drive::Signal(signal) = &drive {
        if kind.starts_with("input") {
            let model = model.unwrap_or_default();
            let message = format!("the model `{model}` is an input, which cannot drive");
            return Err(Trouble::new(message).with_help("choose the type `Device` in KiCad"));
        }
        add("in", signal);
        if has_enable {
            add("en", "1");
        }
    }
    let is_off = drive == Drive::Off;
    if can_receive || is_off {
        let _ = write!(element, " __{name}_level");
    }
    let _ = write!(element, " file=\"{path}\" component=\"{component}\" {key}=\"{pin}\"");
    if let Some(model) = model {
        let _ = write!(element, " model=\"{model}\"");
    }
    let _ = write!(element, " typ={corner}{}", if is_off { " drive=off" } else { "" });
    lines.lines.push(element);
    Ok(lines)
}

/// The values stay as they are written: `high` is no number.
fn params(part: &Part) -> Params {
    let text = field(&part.fields, "Sim.Params").unwrap_or_default();
    Params(value::pairs(text).0)
}

/// KiCad chooses a corner for each value of the file, Ohmic one for all.
fn corner(params: &mut Params) -> Result<String, Trouble> {
    /// Those that a drawing of KiCad 9 can set. Without a word they are typical.
    const VALUES: [&str; 4] = ["vcc", "rpin", "lpin", "cpin"];
    /// KiCad 9.0.7 knows no such parameters, so they only count if they are there.
    const OTHERS: [&str; 3] = ["ccomp", "rwaveform", "fwaveform"];
    let mut chosen: Vec<String> = Vec::new();
    for name in VALUES.into_iter().chain(OTHERS) {
        let value = match params.take(name) {
            Some(value) => value.to_ascii_lowercase(),
            None if OTHERS.contains(&name) => continue,
            None => "typ".to_owned(),
        };
        if !matches!(value.as_str(), "min" | "typ" | "max") {
            return Err(Trouble::new(format!(
                "`{name}` is one of MIN, TYP and MAX, not `{value}`"
            )));
        }
        if !chosen.contains(&value) {
            chosen.push(value);
        }
    }
    let [corner] = &chosen[..] else {
        let message = "the values of an IBIS model must all be of the same corner here";
        return Err(Trouble::new(message).with_help("choose MIN, TYP or MAX for all of them"));
    };
    Ok(corner.clone())
}

fn seconds(params: &mut Params, name: &str) -> Result<Option<f64>, Trouble> {
    let Some(text) = params.take(name) else { return Ok(None) };
    let number = value::in_netlist(&text).and_then(|text| ohmic_base::parse_number(&text));
    match number {
        Some(number) if number >= 0.0 => Ok(Some(number)),
        _ => Err(Trouble::new(format!("`{name}` is `{text}`, which is no positive number"))),
    }
}

fn drive(variant: &str, params: &mut Params) -> Result<Drive, Trouble> {
    match variant {
        "" | "DEVICE" | "IBISDEVICE" => Ok(Drive::Off),
        "DCDRIVER" | "IBISDRIVERDC" => match params.take("dc").as_deref() {
            Some("high") => Ok(Drive::Signal("1".to_owned())),
            Some("low") => Ok(Drive::Signal("0".to_owned())),
            None | Some("hiZ" | "HiZ" | "highZ" | "Z") => Ok(Drive::Off),
            Some(other) => {
                Err(Trouble::new(format!("a constant pin is high, low or hiZ, not `{other}`")))
            }
        },
        "RECTDRIVER" | "IBISDRIVERRECT" => {
            let [on, off, delay, count] =
                ["ton", "toff", "td", "n"].map(|name| seconds(params, name));
            let (Some(on), Some(off)) = (on?, off?) else {
                return Err(Trouble::new(
                    "a rectangular signal needs the parameters `ton` and `toff`",
                ));
            };
            let bits = (0..edges(count?)?).flat_map(|_| [(true, on), (false, off)]);
            signal(false, delay?.unwrap_or(0.0), bits)
        }
        "PRBSDRIVER" | "IBISDRIVERPRBS" => {
            let [rate, delay, count] = ["f0", "td", "n"].map(|name| seconds(params, name));
            let Some(rate) = rate?.filter(|rate| *rate > 0.0) else {
                return Err(Trouble::new(
                    "a random signal needs the parameter `f0`, its bits a second",
                ));
            };
            let bits = shift_register().take(edges(count?)?).map(|bit| (bit, 1.0 / rate));
            signal(true, delay?.unwrap_or(0.0), bits)
        }
        other => {
            let message = format!("a pin of an IBIS file has no type `{other}`");
            let help = "the types are DEVICE, DCDRIVER, RECTDRIVER and PRBSDRIVER";
            Err(Trouble::new(message).with_help(help))
        }
    }
}

fn edges(count: Option<f64>) -> Result<usize, Trouble> {
    let count = count.unwrap_or(1.0);
    if count.fract() != 0.0 || count > MOST_EDGES as f64 {
        return Err(Trouble::new(format!("`n` must be a whole number up to {MOST_EDGES}")));
    }
    Ok(count as usize)
}

/// The bits of the usual register of seven, `x^7 + x^6 + 1`, from the state of KiCad.
fn shift_register() -> impl Iterator<Item = bool> {
    let mut last = [false, true, false, false, true, false, false];
    std::iter::repeat_with(move || {
        let bit = last[0];
        let next = last[0] ^ last[1];
        last.rotate_left(1);
        last[6] = next;
        bit
    })
}

/// A piecewise linear source through levels, each with how long it lasts.
fn signal(
    start: bool,
    delay: f64,
    bits: impl Iterator<Item = (bool, f64)>,
) -> Result<Drive, Trouble> {
    let mut text = format!("PWL( 0 {}", u8::from(start));
    let (mut time, mut level) = (delay, start);
    for (bit, length) in bits {
        if length <= 0.0 {
            return Err(Trouble::new("the times of a signal must be greater than zero"));
        }
        if bit != level {
            let edge = (length * 1e-3).min(1e-12);
            if time > 0.0 {
                let _ = write!(text, " {time:e} {}", u8::from(level));
            }
            let _ = write!(text, " {:e} {}", time + edge, u8::from(bit));
            level = bit;
        }
        time += length;
    }
    Ok(Drive::Signal(text + " )"))
}

/// The `Model_type` of a model in small letters.
fn kind_of(file: &str, model: &str) -> Option<String> {
    let mut is_here = false;
    for line in file.lines() {
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        if first.eq_ignore_ascii_case("[Model]") {
            is_here = words.next().is_some_and(|name| name.eq_ignore_ascii_case(model));
        } else if is_here && first.eq_ignore_ascii_case("Model_type") {
            return words.next().map(str::to_ascii_lowercase);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bits that KiCad 9 writes for 10 MHz.
    #[test]
    fn random_bits_are_those_of_kicad() {
        let bits: String =
            shift_register().take(19).map(|bit| if bit { '1' } else { '0' }).collect();
        assert_eq!(bits, "0100100110110101101");
    }

    #[test]
    fn four_values_choose_the_corner() {
        let corner = |text: &str| corner(&mut Params(value::pairs(text).0)).ok();
        assert_eq!(corner("").as_deref(), Some("typ"));
        assert_eq!(corner("vcc=MIN rpin=MIN lpin=MIN cpin=MIN").as_deref(), Some("min"));
        assert_eq!(corner("vcc=MIN rpin=MIN lpin=MIN cpin=MIN ccomp=MAX"), None);
        assert_eq!(corner("vcc=MIN"), None);
        assert_eq!(corner("vcc=5"), None);
    }

    #[test]
    fn signals_become_corner_points() {
        let drive = |variant: &str, text: &str| drive(variant, &mut Params(value::pairs(text).0));
        let signal = |text: &str| Ok(Drive::Signal(text.to_owned()));
        assert_eq!(
            drive("RECTDRIVER", "ton=1n toff=2n td=0 n=1"),
            signal("PWL( 0 0 1e-12 1 1e-9 1 1.0010000000000002e-9 0 )")
        );
        assert_eq!(
            drive("PRBSDRIVER", "f0=1G td=1n n=2"),
            signal("PWL( 0 1 1e-9 1 1.0010000000000002e-9 0 2e-9 0 2.001e-9 1 )")
        );
        assert_eq!(drive("DCDRIVER", "dc=high"), signal("1"));
        assert_eq!(drive("DCDRIVER", ""), Ok(Drive::Off));
        for (variant, text) in [
            ("RECTDRIVER", "ton=1n"),
            ("RECTDRIVER", "ton=0 toff=1n"),
            ("RECTDRIVER", "ton=x toff=1n"),
            ("PRBSDRIVER", "f0=0"),
            ("PRBSDRIVER", "f0=1 n=1e9"),
            ("DCDRIVER", "dc=5"),
            ("OTHER", ""),
        ] {
            assert!(drive(variant, text).is_err(), "{variant} {text}");
        }
    }
}
