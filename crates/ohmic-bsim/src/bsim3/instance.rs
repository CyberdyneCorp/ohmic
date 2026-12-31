//! Parameters of one BSIM3 element.

use ohmic_base::SimResult;
use ohmic_device::ElementSpec;
use ohmic_models::kit::{InstanceTemperature, Reader};

use crate::common::{Adjustable, Channel, Field, InitialVoltages, Junctions, switch};

/// What an `M` element with a BSIM3 card gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Instance {
    pub(crate) channel: Channel,
    pub(crate) junctions: Junctions,
    pub(crate) initial: InitialVoltages,
    pub(crate) temperature: InstanceTemperature,
    /// Overrides of the card: `nqsmod` and `acnqsmod`.
    pub(crate) transient_nqs: Option<i32>,
    pub(crate) small_signal_nqs: Option<i32>,
    /// How drain and source are shared with neighbours, for `acm` of the card: `geo`.
    pub(crate) sharing: i32,
}

impl Instance {
    /// Reads all parameters of `spec`. Any other one is an error.
    pub(crate) fn read(spec: &ElementSpec) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let r = &mut reader;
        let instance = Self {
            channel: Channel::read(r, &["delvto"])?,
            junctions: Junctions::read(r)?,
            initial: InitialVoltages::read(r)?,
            temperature: InstanceTemperature::read(r)?,
            transient_nqs: switch(r, "nqsmod", &[0, 1])?,
            small_signal_nqs: switch(r, "acnqsmod", &[0, 1])?,
            sharing: r.choice(&["geo"], &[0, 1, 2, 3])?,
        };
        reader.finish(&[])?;
        Ok(instance)
    }
}

impl Adjustable for Instance {
    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let Self { channel, junctions, initial, .. } = self;
        channel.field(name).or(junctions.field(name)).or(initial.field(name))
    }

    fn temperature(&mut self) -> &mut InstanceTemperature {
        &mut self.temperature
    }
}
