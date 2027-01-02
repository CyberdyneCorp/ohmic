//! The result of a comparison.

use ohmic_base::Diagnostic;

use crate::Side;
use crate::circuit::{Circuit, Size};
use crate::kind::Kind;

/// Whether the layout is the circuit of the schematic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every device and net has a partner, and all pins and sizes agree.
    Match,
    /// Something differs.
    Mismatch,
    /// The search was too long. This counts as different.
    Undecided,
}

/// A device in a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceName {
    /// Its name with those of the instances around it.
    pub name: String,
    /// Its model or subcircuit.
    pub class: String,
    /// How many devices of the netlist were joined into it.
    pub count: usize,
    /// Its pins, and the nets at them.
    pub nets: Vec<(String, String)>,
}

impl DeviceName {
    pub(crate) fn new(circuit: &Circuit, at: usize) -> Self {
        let device = &circuit.devices[at];
        let class = &circuit.classes[device.class];
        let nets = device.nets.iter().enumerate();
        Self {
            name: device.name.clone(),
            class: class.name.clone(),
            count: device.count,
            nets: nets
                .map(|(pin, &net)| (class.pin(pin), circuit.nets[net].name.clone()))
                .collect(),
        }
    }
}

impl std::fmt::Display for DeviceName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}`", self.name)?;
        match self.count {
            1 => Ok(()),
            2 => f.write_str(" (and 1 joined to it)"),
            count => write!(f, " (and {} joined to it)", count - 1),
        }
    }
}

/// What was compared of one sort of device. Pairs of numbers are for layout and schematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassReport {
    /// The model or subcircuit.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// How many the netlists have.
    pub drawn: [usize; 2],
    /// How many are left once those in parallel and in series are joined.
    pub devices: [usize; 2],
    /// How many a rule has left out.
    pub left_out: [usize; 2],
    /// The sizes that were compared.
    pub sizes: Vec<String>,
    /// Parameters that were given and not compared.
    pub ignored: Vec<String>,
    /// Whether it is a subcircuit with a definition whose inside was not compared.
    pub is_only_pins: bool,
}

impl ClassReport {
    pub(crate) const fn left_out(name: String) -> Self {
        Self {
            name,
            kind: Kind::Cell,
            drawn: [0, 0],
            devices: [0, 0],
            left_out: [0, 0],
            sizes: Vec::new(),
            ignored: Vec::new(),
            is_only_pins: false,
        }
    }
}

/// A size that differs, in layout and schematic. `None` means that it is not given there.
#[derive(Clone, Debug, PartialEq)]
pub struct SizeDifference {
    /// The two devices.
    pub devices: [DeviceName; 2],
    /// The size.
    pub size: String,
    /// Its values.
    pub values: [Option<Size>; 2],
}

/// A pin that is somewhere else, or that one side does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinDifference {
    /// Its name.
    pub pin: String,
    /// What the layout and the schematic have there. If both circuits have the pin, these are
    /// nets of the schematic: where the layout has the pin, and where it belongs. Otherwise the
    /// side that has the pin has its name here.
    pub nets: [Option<String>; 2],
}

/// Nets of one side that are a single one on the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrongNet {
    /// The single one: in the layout for a short, in the schematic for an open.
    pub net: String,
    /// The several nets.
    pub parts: Vec<String>,
}

/// A pin of a device at a wrong net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrongPin {
    /// The device in layout and schematic.
    pub devices: [DeviceName; 2],
    /// The pin.
    pub pin: String,
    /// The nets that it is at.
    pub nets: [String; 2],
}

/// A cell that was compared once for all its calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepeatedCell {
    /// Its name in the schematic.
    pub name: String,
    /// How often layout and schematic have it, with the calls inside of other cells.
    pub calls: [usize; 2],
}

/// What a comparison has found.
///
/// After [`Verdict::Mismatch`] the lists say where the circuits differ. The verdict is certain, and
/// `sizes` and `pins` are, too, when all else is empty. `shorts`, `opens`, `wrong_pins` and
/// `lonely` are the most likely reasons: one mistake can have several explanations.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The answer.
    pub verdict: Verdict,
    /// The cells that were compared. A main circuit has no name.
    pub cells: [Option<String>; 2],
    /// How many nets were compared.
    pub nets: [usize; 2],
    /// How many nets had to be the same by name: pins and global nets that both sides have.
    /// With none, two circuits match whatever their inputs and outputs are called.
    pub named: usize,
    /// Every sort of device, by name.
    pub classes: Vec<ClassReport>,
    /// Sizes that differ.
    pub sizes: Vec<SizeDifference>,
    /// Pins that differ.
    pub pins: Vec<PinDifference>,
    /// Nets of the layout that are several in the schematic.
    pub shorts: Vec<WrongNet>,
    /// Nets of the schematic that are several in the layout.
    pub opens: Vec<WrongNet>,
    /// Pins of devices at other nets.
    pub wrong_pins: Vec<WrongPin>,
    /// Devices without a partner, of the layout and of the schematic.
    pub lonely: [Vec<DeviceName>; 2],
    /// What the netlists of layout and schematic say without effect.
    pub warnings: [Vec<Diagnostic>; 2],
    /// What the verdict does not cover, such as the inside of a cell of which only the pins were
    /// compared. Each is a few words.
    pub not_checked: Vec<String>,
}

impl Report {
    /// Whether the report names a place where the circuits differ.
    #[must_use]
    pub fn has_reason(&self) -> bool {
        !(self.sizes.is_empty()
            && self.pins.is_empty()
            && self.shorts.is_empty()
            && self.opens.is_empty()
            && self.wrong_pins.is_empty()
            && self.lonely.iter().all(Vec::is_empty))
    }

    /// Devices of one side without a partner.
    #[must_use]
    pub fn lonely(&self, side: Side) -> &[DeviceName] {
        &self.lonely[side as usize]
    }
}
