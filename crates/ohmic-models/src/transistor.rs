//! Parameters that the elements of field-effect transistors share.

use crate::params::{Reader, above_zero, device_error, finite, not_negative};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::tune::multiplier;
use ohmic_base::SimResult;
use ohmic_device::{ModelCard, Tunable};

/// Length and width when the element gives none, in metres. ngspice has the same.
const DEFAULT_SIZE: f64 = 5e-6;

/// A parameter of an element.
pub enum Field<'a> {
    /// One that always has a value.
    Number(&'a mut f64),
    /// One that may be left open.
    Open(&'a mut Option<f64>),
}

/// The parameters of an element by name, to read and change them.
pub trait Adjustable: Copy {
    /// The parameter `name`, if a number may change it.
    fn field(&mut self, name: &str) -> Option<Field<'_>>;

    /// Its temperature.
    fn temperature(&mut self) -> &mut InstanceTemperature;

    /// Changes the parameter `name` of the element `element`. Returns false when
    /// there is none that can change.
    fn set(&mut self, element: &str, name: &str, value: f64) -> SimResult<bool> {
        if self.temperature().set(name, value) {
            return Ok(true);
        }
        let Some(field) = self.field(name) else { return Ok(false) };
        let value = match name {
            "l" | "w" | "m" => above_zero(element, name, value)?,
            "ad" | "as" | "pd" | "ps" | "nrd" | "nrs" => not_negative(element, name, value)?,
            _ => finite(element, name, value)?,
        };
        match field {
            Field::Number(number) => *number = value,
            Field::Open(open) => *open = Some(value),
        }
        Ok(true)
    }

    /// The value of the parameter `name`. As in ngspice, one that is open is 1
    /// for the squares of a diffusion, and zero elsewhere.
    fn get(&self, name: &str) -> Option<f64> {
        let mut own = *self;
        if name == "temp" {
            return Some(own.temperature().kelvin() - CELSIUS);
        }
        let open = if matches!(name, "nrd" | "nrs") { 1.0 } else { 0.0 };
        own.field(name).map(|field| match field {
            Field::Number(number) => *number,
            Field::Open(value) => value.unwrap_or(open),
        })
    }

    /// The parameters that `.sens` varies: the size, the temperature, and those
    /// of the others and of `more` that have an effect here.
    fn tunables(&self, more: &[&str]) -> Vec<Tunable> {
        let mut own = *self;
        let always = |name: &str| Some(Tunable::new(name, self.get(name)?));
        let mut list: Vec<_> = ["w", "l"].into_iter().filter_map(always).collect();
        list.extend(self.get("m").and_then(multiplier));
        let others = ["ad", "as", "pd", "ps", "nrd", "nrs", "delvto", "mulu0"];
        for name in others.iter().chain(more) {
            let usual = if *name == "mulu0" { 1.0 } else { 0.0 };
            let value = own.field(name).and_then(|field| match field {
                Field::Number(number) => Some(*number),
                Field::Open(open) => *open,
            });
            list.extend(value.filter(|v| *v != usual).map(|v| Tunable::new(*name, v)));
        }
        list.extend(always("temp"));
        list
    }
}

/// The channel as drawn, and its changes for one element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// Drawn length in metres.
    pub length: f64,
    /// Drawn width in metres, of all fingers together.
    pub width: f64,
    /// Number of equal transistors in parallel.
    pub multiplier: f64,
    /// Added to the threshold, in volts: `delvto`.
    pub threshold_shift: f64,
    /// Factor on the low-field mobility: `mulu0`.
    pub mobility_factor: f64,
}

impl Channel {
    /// Reads `l`, `w`, `m`, `mulu0` and the names in `shift`.
    pub fn read(reader: &mut Reader<'_>, shift: &[&'static str]) -> SimResult<Self> {
        Ok(Self {
            threshold_shift: reader.or(shift, 0.0)?,
            mobility_factor: reader.or(&["mulu0"], 1.0)?,
            ..Self::bare(reader)?
        })
    }

    /// Reads `l`, `w` and `m`, for a model that has no more.
    pub fn bare(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            length: reader.positive(&["l"], DEFAULT_SIZE)?,
            width: reader.positive(&["w"], DEFAULT_SIZE)?,
            multiplier: reader.positive(&["m"], 1.0)?,
            threshold_shift: 0.0,
            mobility_factor: 1.0,
        })
    }

    /// The parameter `name`, if it is one of these.
    pub fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let number = match name {
            "l" => &mut self.length,
            "w" => &mut self.width,
            "m" => &mut self.multiplier,
            "delvto" => &mut self.threshold_shift,
            "mulu0" => &mut self.mobility_factor,
            _ => return None,
        };
        Some(Field::Number(number))
    }

    /// Fails when a changed size belongs to another bin of the model than
    /// `card`: the other cards are not known any more once a circuit is built.
    /// The bin may be for the width of one of the `fingers`.
    pub fn check_bin(&self, name: &str, card: &ModelCard, fingers: f64) -> SimResult<()> {
        let Self { length, width, .. } = *self;
        let fits = card
            .bin
            .is_none_or(|bin| bin.holds(length, width) || bin.holds(length, width / fingers));
        if fits {
            return Ok(());
        }
        let message = format!(
            "l={length:e} and w={width:e} are outside the bin `{}` that this element was built \
             with; change the size in the netlist or with a parameter",
            card.name
        );
        Err(device_error(name, message))
    }
}

/// The source and drain regions. `None` is what the element does not give, for
/// which some models work out a value of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Junctions {
    /// Area in square metres: `ad`, `as`.
    pub drain_area: Option<f64>,
    /// The same at the source.
    pub source_area: Option<f64>,
    /// Perimeter in metres: `pd`, `ps`.
    pub drain_perimeter: Option<f64>,
    /// The same at the source.
    pub source_perimeter: Option<f64>,
    /// Number of squares of the diffusion: `nrd`, `nrs`.
    pub drain_squares: Option<f64>,
    /// The same at the source.
    pub source_squares: Option<f64>,
}

impl Junctions {
    /// Reads all of them.
    pub fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            drain_area: magnitude(reader, "ad")?,
            source_area: magnitude(reader, "as")?,
            drain_perimeter: magnitude(reader, "pd")?,
            source_perimeter: magnitude(reader, "ps")?,
            drain_squares: magnitude(reader, "nrd")?,
            source_squares: magnitude(reader, "nrs")?,
        })
    }

    /// The parameter `name`, if it is one of these.
    pub fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let open = match name {
            "ad" => &mut self.drain_area,
            "as" => &mut self.source_area,
            "pd" => &mut self.drain_perimeter,
            "ps" => &mut self.source_perimeter,
            "nrd" => &mut self.drain_squares,
            "nrs" => &mut self.source_squares,
            _ => return None,
        };
        Some(Field::Open(open))
    }
}

/// Where the solution starts: `off`, `ic` and its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InitialVoltages {
    /// Whether the transistor is off in the first iteration.
    pub off: bool,
    /// Initial `vds`, `vgs` and `vbs` with their real signs.
    pub voltages: [Option<f64>; 3],
}

impl InitialVoltages {
    /// Reads `off`, `ic` and its parts.
    pub fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let off = reader.flag("off")?;
        let list = reader.list("ic", 3)?;
        let mut voltages = [None; 3];
        for (index, name) in ["icvds", "icvgs", "icvbs"].into_iter().enumerate() {
            voltages[index] = reader.number(&[name])?.or(list.get(index).copied());
        }
        Ok(Self { off, voltages })
    }

    /// The parameter `name`, if it is one of these.
    pub fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let index = ["icvds", "icvgs", "icvbs"].iter().position(|known| *known == name)?;
        Some(Field::Open(&mut self.voltages[index]))
    }

    /// The first guess for `vgs`, `vds` and `vbs`, with the sign of an n-channel
    /// transistor with this `threshold`.
    pub fn start(&self, polarity: f64, threshold: f64) -> [f64; 3] {
        match self.voltages {
            [None, None, None] if self.off => [0.0; 3],
            // Just conducting.
            [None, None, None] => [threshold + 0.1, 0.1, 0.0],
            _ => self.over(polarity, [0.0; 3]),
        }
    }

    /// `vgs`, `vds` and `vbs` where they are given, and those of the nodes elsewhere.
    pub fn over(&self, polarity: f64, [vgs, vds, vbs]: [f64; 3]) -> [f64; 3] {
        let or = |given: Option<f64>, node| given.map_or(node, |volts| polarity * volts);
        let [given_vds, given_vgs, given_vbs] = self.voltages;
        [or(given_vgs, vgs), or(given_vds, vds), or(given_vbs, vbs)]
    }
}

/// A number that is zero or more, if given.
pub fn magnitude(reader: &mut Reader<'_>, name: &'static str) -> SimResult<Option<f64>> {
    match reader.number(&[name])? {
        None => Ok(None),
        Some(_) => reader.magnitude(&[name], 0.0).map(Some),
    }
}

/// One of the whole numbers in `allowed`, if given: a switch between equations.
pub fn switch(
    reader: &mut Reader<'_>,
    name: &'static str,
    allowed: &'static [i32],
) -> SimResult<Option<i32>> {
    match reader.number(&[name])? {
        None => Ok(None),
        Some(_) => reader.choice(&[name], allowed).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::{ParamSet, SizeBin};

    use super::*;

    #[test]
    fn a_changed_size_has_to_stay_in_its_bin() {
        let bin = Some(SizeBin { length: [1e-6, 2e-6], width: [1e-6, 10e-6] });
        let params = ParamSet::default();
        let mut card = ModelCard { name: "n.1".to_owned(), kind: "nmos".to_owned(), params, bin };
        let check = |card: &ModelCard, length, width, fingers| {
            let channel = Channel {
                length,
                width,
                multiplier: 1.0,
                threshold_shift: 0.0,
                mobility_factor: 1.0,
            };
            channel.check_bin("m1", card, fingers)
        };
        assert!(check(&card, 1.5e-6, 5e-6, 1.0).is_ok());
        assert!(check(&card, 1.5e-6, 20e-6, 4.0).is_ok());
        let error = check(&card, 3e-6, 5e-6, 1.0).unwrap_err().to_string();
        assert!(error.contains("`n.1`") && error.contains("l=3e-6"), "{error}");
        card.bin = None;
        assert!(check(&card, 3e-6, 5e-6, 1.0).is_ok());
    }
}
