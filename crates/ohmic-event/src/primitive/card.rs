//! Timing models and I/O models.

use ohmic_base::SimResult;
use ohmic_device::ParamValue;

use super::{DelayChoice, DigitalOptions, Drive};
use crate::params::{Reader, SHORTEST};
use crate::timing::Switching;

/// The names of the smallest, typical and largest value of a time.
type Names = [&'static str; 3];

macro_rules! names {
    ($($stem:literal),*) => {
        [$([concat!($stem, "mn"), concat!($stem, "ty"), concat!($stem, "mx")]),*]
    };
}

/// How a delay follows from what a timing model gives.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rules<'a> {
    pub(crate) choice: DelayChoice,
    pub(crate) options: &'a DigitalOptions,
}

impl Rules<'_> {
    /// Fills in the values that are missing and picks one.
    pub(crate) fn pick(&self, [minimum, typical, maximum]: [Option<f64>; 3]) -> f64 {
        let (low, high) = (self.options.minimum_scale, self.options.maximum_scale);
        let typical = typical.unwrap_or(match (minimum, maximum) {
            (Some(minimum), Some(maximum)) => f64::midpoint(minimum, maximum),
            (Some(minimum), None) => minimum / low,
            (None, Some(maximum)) => maximum / high,
            (None, None) => 0.0,
        });
        match self.choice {
            DelayChoice::Minimum => minimum.unwrap_or(low * typical),
            DelayChoice::Typical => typical,
            DelayChoice::Maximum => maximum.unwrap_or(high * typical),
        }
    }

    fn delay(&self, reader: &mut Reader<'_>, names: Names) -> SimResult<f64> {
        let mut values = [None; 3];
        for (value, name) in values.iter_mut().zip(names) {
            *value = reader.known_duration(name)?;
        }
        Ok(self.pick(values))
    }

    /// Reads a time that is a limit and no delay. Those that are missing do not
    /// follow from the others by a factor.
    fn limit(&self, reader: &mut Reader<'_>, names: Names) -> SimResult<f64> {
        let [minimum, typical, maximum] = names.map(|name| reader.known_duration(name));
        let (minimum, typical, maximum) = (minimum?, typical?, maximum?);
        let least = minimum.unwrap_or(0.0);
        let most = maximum.or(typical).unwrap_or(least);
        Ok(match self.choice {
            DelayChoice::Minimum => least,
            DelayChoice::Typical => typical.unwrap_or(f64::midpoint(least, most)),
            DelayChoice::Maximum => most,
        })
    }
}

/// The limits of a `RAM`, in seconds. Zero is no limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limits {
    /// How long the address must be stable before the write enable rises and
    /// after it falls.
    pub(crate) address: [f64; 2],
    /// The same for the data.
    pub(crate) data: [f64; 2],
    /// How long the write enable must be low and high.
    pub(crate) widths: [f64; 2],
}

/// The delays of a converter to digital, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ConversionTimes {
    /// From the start of a conversion to the status.
    pub(crate) status: f64,
    /// From there to the data.
    pub(crate) data: f64,
    /// From there to the end of the status.
    pub(crate) end: f64,
}

/// What the network adds to the delays of one output.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Load {
    /// More delay of a change to one, due to the capacitance of the node.
    pub(crate) rise: f64,
    pub(crate) fall: f64,
}

/// The delays of an output from the raw ones: rise, fall, high to off, low to
/// off, off to high, off to low.
fn switching(raw: [f64; 6], load: Load, narrowest: Option<f64>) -> Switching {
    // The load has no effect on an output without a delay.
    let loaded = |delay: f64, load: f64| if delay > 0.0 { delay + load } else { delay };
    let [rise, fall, high_to_off, low_to_off, off_to_high, off_to_low] = raw;
    Switching {
        rise: loaded(rise, load.rise).max(SHORTEST),
        fall: loaded(fall, load.fall).max(SHORTEST),
        high_to_off: high_to_off.max(SHORTEST),
        low_to_off: low_to_off.max(SHORTEST),
        off_to_high: loaded(off_to_high, load.rise).max(SHORTEST),
        off_to_low: loaded(off_to_low, load.fall).max(SHORTEST),
        inertial: true,
        narrowest: narrowest.unwrap_or(f64::INFINITY),
    }
}

/// The delays of an output that never switches off.
fn plain(rise: f64, fall: f64, load: Load, narrowest: Option<f64>) -> Switching {
    // One too weak to drive its node looks as if it was off.
    switching([rise, fall, fall, rise, rise, fall], load, narrowest)
}

/// The same delay for every change, as a rule of `PINDLY` gives it.
pub(crate) fn constant(delay: f64, load: Load, narrowest: Option<f64>) -> Switching {
    switching([delay; 6], load, narrowest)
}

/// Reads a model of type `ugate`, or `utgate` for outputs that can be off.
pub(crate) fn gate_delays(
    reader: &mut Reader<'_>,
    rules: Rules<'_>,
    has_enable: bool,
) -> SimResult<impl Fn(Load, Option<f64>) -> Switching + use<>> {
    let names = names!["tplh", "tphl", "tphz", "tplz", "tpzh", "tpzl"];
    let used = if has_enable { 6 } else { 2 };
    let mut raw = [0.0; 6];
    for (delay, names) in raw.iter_mut().zip(names).take(used) {
        *delay = rules.delay(reader, names)?;
    }
    Ok(move |load, narrowest| switching(raw, load, narrowest))
}

/// Reads a model of type `ueff`, or `ugff` for latches. The delays are those
/// after the clock or gate, after preset or clear, and after the data.
pub(crate) fn flop_delays(
    reader: &mut Reader<'_>,
    rules: Rules<'_>,
    is_latch: bool,
) -> SimResult<impl Fn(Load, Option<f64>) -> [Switching; 3] + use<>> {
    let clock = if is_latch { names!["tpgqlh", "tpgqhl"] } else { names!["tpclkqlh", "tpclkqhl"] };
    let preset = names!["tppcqlh", "tppcqhl"];
    let data = names!["tpdqlh", "tpdqhl"];
    let mut raw = [[0.0; 2]; 3];
    let used = if is_latch { 3 } else { 2 };
    for (pair, names) in raw.iter_mut().zip([clock, preset, data]).take(used) {
        *pair = [rules.delay(reader, names[0])?, rules.delay(reader, names[1])?];
    }
    if !is_latch {
        // Data only count at an edge. An unknown clock may have one right then.
        raw[2] = raw[0];
    }
    let limits: &[Names] = if is_latch {
        &names!["thdg", "tsudg", "tsupcgh", "twpcl", "twgh"]
    } else {
        &names![
            "thdclk",
            "tsudclk",
            "tsupcclkh",
            "twpcl",
            "twclkl",
            "twclkh",
            "tsuceclk",
            "thceclk"
        ]
    };
    let mut has_limit = false;
    for name in limits.iter().flatten() {
        has_limit |= reader.known_duration(name)?.is_some_and(|time| time > 0.0);
    }
    if has_limit {
        reader.warn("setup times, hold times and pulse widths are not checked");
    }
    Ok(move |load, narrowest| raw.map(|[rise, fall]| plain(rise, fall, load, narrowest)))
}

/// Reads the delays of a model of type `urom`, or `uram` for a memory that one
/// can write to.
pub(crate) fn memory_delays(
    reader: &mut Reader<'_>,
    rules: Rules<'_>,
    is_writable: bool,
) -> SimResult<impl Fn(Load, Option<f64>) -> Switching + use<>> {
    let address = names!["tpadh", "tpadl"];
    let enable = if is_writable {
        names!["tperdhz", "tperdlz", "tperdh", "tperdl"]
    } else {
        names!["tpedhz", "tpedlz", "tpedh", "tpedl"]
    };
    let mut raw = [0.0; 6];
    for (delay, names) in raw.iter_mut().zip(address.into_iter().chain(enable)) {
        *delay = rules.delay(reader, names)?;
    }
    Ok(move |load, narrowest| switching(raw, load, narrowest))
}

/// Reads the limits of a model of type `uram`.
pub(crate) fn memory_limits(reader: &mut Reader<'_>, rules: Rules<'_>) -> SimResult<Limits> {
    let mut pair = |names: [Names; 2]| -> SimResult<[f64; 2]> {
        Ok([rules.limit(reader, names[0])?, rules.limit(reader, names[1])?])
    };
    Ok(Limits {
        address: pair(names!["tsuaew", "thaew"])?,
        data: pair(names!["tsudew", "thdew"])?,
        widths: pair(names!["twewl", "twewh"])?,
    })
}

/// Reads a model of type `uadc`.
pub(crate) fn conversion_times(
    reader: &mut Reader<'_>,
    rules: Rules<'_>,
) -> SimResult<ConversionTimes> {
    let [status, data, end] = names!["tpcs", "tpsd", "tpds"];
    Ok(ConversionTimes {
        status: rules.delay(reader, status)?,
        data: rules.delay(reader, data)?,
        end: rules.delay(reader, end)?,
    })
}

/// Reads a model of type `udac`: how long the output takes to follow.
pub(crate) fn settling_time(reader: &mut Reader<'_>, rules: Rules<'_>) -> SimResult<f64> {
    /// What applies when the model gives none of the three.
    const USUAL: f64 = 10e-9;
    let [names] = names!["tsw"];
    let mut is_known = false;
    for name in names {
        is_known |= reader.known_duration(name)?.is_some();
    }
    Ok(if is_known { rules.delay(reader, names)? } else { USUAL }.max(SHORTEST))
}

/// Reads a model of type `udly`.
pub(crate) fn line_delay(
    reader: &mut Reader<'_>,
    rules: Rules<'_>,
) -> SimResult<impl Fn(Load, Option<f64>) -> Switching + use<>> {
    let [names] = names!["dly"];
    let delay = rules.delay(reader, names)?;
    Ok(move |load, _| Switching { inertial: false, ..plain(delay, delay, load, None) })
}

/// The parameters of an I/O model that name subcircuits.
const SUBCIRCUITS: [&str; 9] =
    ["digpower", "atod1", "atod2", "atod3", "atod4", "dtoa1", "dtoa2", "dtoa3", "dtoa4"];
/// How long the outputs of these need.
const LEADS: [&str; 8] =
    ["tswlh1", "tswlh2", "tswlh3", "tswlh4", "tswhl1", "tswhl2", "tswhl3", "tswhl4"];

/// What an I/O model says about the inputs and outputs of its devices.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IoModel {
    /// Resistance of an output that is one.
    pub(crate) high: f64,
    /// And of one that is zero.
    pub(crate) low: f64,
    /// Capacitance of an input.
    pub(crate) input_load: f64,
    /// Capacitance of an output.
    pub(crate) output_load: f64,
    /// Resistance of an output that is off.
    pub(crate) off: f64,
    /// Resistance of an input.
    pub(crate) leakage: f64,
    /// How long a node must keep its level without a driver to count as a
    /// capacitor.
    pub(crate) storage: f64,
    /// `TPWRT`: the shortest pulse that is not simply swallowed.
    pub(crate) narrowest: Option<f64>,
}

impl IoModel {
    /// No output has less than `least` ohms.
    pub(crate) fn read(reader: &mut Reader<'_>, least: f64) -> SimResult<Self> {
        let size = |reader: &mut Reader<'_>, name, default| match reader.number(name, default)? {
            value if value >= 0.0 => Ok(value),
            value => reader.error(format!("`{name}` is {value}, but it must not be negative")),
        };
        let model = Self {
            high: size(reader, "drvh", 50.0)?.max(least),
            low: size(reader, "drvl", 50.0)?.max(least),
            input_load: size(reader, "inld", 0.0)?,
            output_load: size(reader, "outld", 0.0)?,
            off: reader.positive("drvz", 250e3)?,
            leakage: reader.positive("inr", 30e3)?,
            storage: reader.positive("tstoremn", 1e-3)?,
            narrowest: reader.duration("tpwrt")?,
        };
        // Others use these where a node is analog, too.
        for name in SUBCIRCUITS {
            if !matches!(reader.peek(name), None | Some(ParamValue::Text(_))) {
                return reader.error(format!("`{name}` is the name of a subcircuit"));
            }
        }
        for name in LEADS {
            reader.duration(name)?;
        }
        Ok(model)
    }

    /// How firmly an output drives its node.
    pub(crate) fn drive(&self, options: &DigitalOptions) -> Drive {
        Drive { high: options.rank(self.high), low: options.rank(self.low) }
    }

    /// The delay that this capacitance adds to an output.
    pub(crate) fn load(&self, capacitance: f64) -> Load {
        let delay = |ohms: f64| ohms * capacitance * std::f64::consts::LN_2;
        Load { rise: delay(self.high), fall: delay(self.low) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::{Level, State};
    use crate::params::test_card;

    const NS: f64 = 1e-9;

    fn rules(choice: DelayChoice, options: &DigitalOptions) -> Rules<'_> {
        Rules { choice, options }
    }

    #[test]
    fn missing_delays_follow_from_the_others() {
        let options = DigitalOptions::default();
        for (given, expected) in [
            ([None, None, None], [0.0, 0.0, 0.0]),
            ([None, Some(10.0), None], [4.0, 10.0, 16.0]),
            ([Some(4.0), None, Some(8.0)], [4.0, 6.0, 8.0]),
            ([Some(4.0), None, None], [4.0, 10.0, 16.0]),
            ([None, None, Some(16.0)], [4.0, 10.0, 16.0]),
            ([Some(1.0), Some(2.0), Some(3.0)], [1.0, 2.0, 3.0]),
        ] {
            let choices = [DelayChoice::Minimum, DelayChoice::Typical, DelayChoice::Maximum];
            let found = choices.map(|choice| rules(choice, &options).pick(given));
            let close = found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-12);
            assert!(close, "{given:?}: {found:?} instead of {expected:?}");
        }
    }

    #[test]
    fn an_output_that_switches_off_has_six_delays() {
        let values = [("tplhty", 1.0), ("tphlty", 2.0), ("tphzty", 3.0), ("tplzty", 4.0)];
        let values: Vec<_> = values.into_iter().chain([("tpzhty", 5.0), ("tpzlty", 6.0)]).collect();
        let card = test_card("utgate", &values);
        let options = DigitalOptions::default();
        let mut reader = Reader::new("u1", &card);
        let delays = gate_delays(&mut reader, rules(DelayChoice::Typical, &options), true).unwrap();
        assert!(reader.finish().unwrap().is_empty());
        let switching = delays(Load { rise: 0.1, fall: 0.2 }, None);
        let state = |text: &str| match text {
            "z" => State::FLOATING,
            _ => State::forced(State::parse(&format!("{text}s")).unwrap().level),
        };
        for (from, to, expected) in [
            ("0", "1", 1.1),
            ("1", "0", 2.2),
            ("1", "z", 3.0),
            ("0", "z", 4.0),
            ("z", "1", 5.1),
            ("z", "0", 6.2),
            // Unknown levels: as early as possible, and back as late as possible.
            ("0", "U", 1.1),
            ("1", "U", 2.2),
            ("U", "z", 4.0),
            ("z", "U", 5.1),
        ] {
            assert_eq!(switching.delay(state(from), state(to)), expected, "{from} to {to}");
        }
        // Without a delay the load has no effect either.
        let none = plain(0.0, 1.0, Load { rise: 1.0, fall: 1.0 }, None);
        assert_eq!((none.rise, none.fall), (SHORTEST, 2.0));
        let bad = test_card("ugate", &[("tplhty", -2.0)]);
        let mut reader = Reader::new("u1", &bad);
        assert!(gate_delays(&mut reader, rules(DelayChoice::Typical, &options), false).is_err());
    }

    #[test]
    fn unchecked_limits_leave_a_note() {
        let options = DigitalOptions::default();
        let notes = |values: &[(&str, f64)]| {
            let card = test_card("ueff", values);
            let mut reader = Reader::new("u1", &card);
            let rules = rules(DelayChoice::Typical, &options);
            assert!(flop_delays(&mut reader, rules, false).is_ok());
            reader.finish().unwrap()
        };
        assert!(notes(&[("tpclkqlhty", NS), ("tsudclkmn", 0.0)]).is_empty());
        assert!(notes(&[("tsudclkmn", NS)])[0].contains("not checked"));
    }

    #[test]
    fn io_models_give_strength_and_load() {
        let card = test_card("uio", &[("drvh", 2e6), ("drvl", 200.0), ("inld", 3e-12)]);
        let mut reader = Reader::new("u1", &card);
        let io = IoModel::read(&mut reader, 2.0).unwrap();
        // 200 ohms are in the middle between 2 and 20000 on the scale.
        let drive = io.drive(&DigitalOptions::default());
        assert_eq!((drive.high, drive.low), (0, 32));
        assert_eq!(drive.state(Level::Unknown).strength, drive.state(Level::Zero).strength);
        let strongest = test_card("uio", &[("drvh", 0.0)]);
        assert_eq!(IoModel::read(&mut Reader::new("u1", &strongest), 2.0).unwrap().high, 2.0);
        for wrong in [("atod2", 1.0), ("tswlh1", -1.0), ("drvl", -1.0), ("inr", 0.0)] {
            let card = test_card("uio", &[wrong]);
            assert!(IoModel::read(&mut Reader::new("u1", &card), 2.0).is_err(), "{wrong:?}");
        }
        let load = io.load(10e-12);
        assert!((load.fall / (200.0 * 10e-12 * 2f64.ln()) - 1.0).abs() < 1e-12);
    }
}
