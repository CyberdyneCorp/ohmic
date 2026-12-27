//! From the code models of lines to [`telegraph`].

use std::sync::Arc;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::DeviceModel;

use super::{Builder, CodeInstance};
use crate::catalogue::Connection;
use crate::microstrip::{self, End, LIGHT_SPEED};
use crate::params::{Reader, device_error};
use crate::telegraph::{self, Guide, Mode, Wave};

/// Nepers in a decibel.
const NEPERS: f64 = std::f64::consts::LN_10 / 20.0;

impl Builder<'_> {
    /// `tline`, `cpline`, `mlin` and `cpmlin`.
    pub(super) fn guide(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let ends = ends(instance)?;
        let modes = match instance.model.kind.as_str() {
            "tline" => vec![Mode::Steady(steady(reader, ["z", "a"], 1.0)?)],
            "cpline" => {
                let mut modes = Vec::new();
                for (names, permittivity) in [(["ze", "ae"], "ere"), (["zo", "ao"], "ero")] {
                    let permittivity = reader.positive(permittivity, 1.0)?;
                    modes.push(Mode::Steady(steady(reader, names, permittivity)?));
                }
                modes
            }
            "mlin" => {
                let has_delay = self.has_delay(reader)?;
                let guide = Arc::new(microstrip::strip(reader)?);
                vec![Mode::Guided { guide, has_delay }]
            }
            _ => {
                let has_delay = self.has_delay(reader)?;
                let pair = microstrip::pair(reader)?;
                let guided =
                    |mode| Mode::Guided { guide: Arc::new(mode) as Arc<dyn Guide>, has_delay };
                pair.map(guided).into()
            }
        };
        let options = self.surroundings.options;
        let initial = &mut self.digital.drives;
        let whose = (instance.name.as_str(), &ends[..]);
        let (mut line, memories) =
            telegraph::guided(whose, modes, self.layout, options, |layout| {
                initial.push(0.0);
                layout.drive()
            });
        line.set_temperature(options)?;
        self.add_line(line, memories);
        Ok(())
    }

    /// Reads `tranmodel`, and says what a strip lacks while time passes.
    fn has_delay(&self, reader: &mut Reader<'_>) -> SimResult<bool> {
        let has_delay = reader.choice("tranmodel", [Ok(false), Ok(true)])?;
        if self.surroundings.has_time {
            reader.warn(if has_delay {
                "over time the strip has no losses and is the same at every frequency"
            } else {
                "over time the strip is a wire without a delay; `tranmodel=1` gives it one"
            });
        }
        Ok(has_delay)
    }

    /// `msopen`.
    pub(super) fn open_end(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let Some(&Connection::Conductance(ends)) = instance.ports[0].first() else {
            return Ok(());
        };
        let end = microstrip::end(reader)?;
        if self.surroundings.has_time {
            reader.warn("over time the end of the strip has no capacitance");
        }
        self.ends.push(End::new(self.layout, instance.name.clone(), ends, end));
        Ok(())
    }
}

/// A line that is the same at every frequency, by the names of its impedance and
/// its attenuation in decibels per metre.
fn steady(
    reader: &mut Reader<'_>,
    [impedance, attenuation]: [&'static str; 2],
    permittivity: f64,
) -> SimResult<Wave> {
    let length = reader.positive("l", 1.0)?;
    Ok(Wave {
        impedance: reader.positive(impedance, 50.0)?,
        delay: length * permittivity.sqrt() / LIGHT_SPEED,
        loss: length * NEPERS * reader.not_negative(attenuation, 0.0)?,
    })
}

/// The nodes of each end: those of the first conductor at the near and the far
/// end, then those of the second one. A port that measures a voltage has the nodes
/// of the end to which it belongs.
fn ends(instance: &CodeInstance) -> SimResult<Vec<[Unknown; 2]>> {
    let nodes = |connections: &Vec<Connection>| match connections.first() {
        Some(&(Connection::Resistance(nodes) | Connection::Voltage(nodes))) => nodes,
        _ => [Unknown::GROUND; 2],
    };
    let (own, sensing) = instance.ports.split_at(instance.ports.len() / 2);
    let mut ends: Vec<_> = own.iter().map(nodes).collect();
    if ends != sensing.iter().map(nodes).collect::<Vec<_>>() {
        let message = "the second half of the ports measures the voltages of the first half, so \
                       it needs the same nodes in the same order";
        return Err(device_error(&instance.name, message));
    }
    if let [_, _, far, near] = &mut ends[..] {
        std::mem::swap(far, near);
    }
    Ok(ends)
}
