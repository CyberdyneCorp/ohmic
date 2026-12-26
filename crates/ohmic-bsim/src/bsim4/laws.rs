//! All laws of one transistor, and its currents and charges at one bias.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::{Dual, Heating};

use super::card::Card;
use super::channel::{Channel, Flowing};
use super::charge::{ChannelCharge, Overlap};
use super::geometry::Diffusion;
use super::instance::Instance;
use super::junction::Junction;
use super::noise::NoiseLaw;
use super::resistance::{BodyResistance, GateResistance, OuterResistance};
use super::setup::Setup;
use super::tunnel::{BandToBand, Oxide};
use crate::common::{Charges, GATE, Mode, Notes, from_drain};

/// The laws, for one size and temperature.
#[derive(Clone, Debug)]
pub(super) struct Laws {
    channel: Channel,
    oxide: Option<Oxide>,
    /// At the source and at the drain.
    band_to_band: [Option<BandToBand>; 2],
    pub(super) junctions: [Junction; 2],
    channel_charge: Option<ChannelCharge>,
    /// Of the gate over source and drain, and over the bulk in F.
    pub(super) overlaps: [Overlap; 2],
    pub(super) bulk_overlap: f64,
    /// Conductances in series with source and drain in S.
    pub(super) series: [f64; 2],
    pub(super) outer: OuterResistance,
    pub(super) gate: GateResistance,
    pub(super) body: BodyResistance,
    pub(super) noise: NoiseLaw,
    /// Areas and perimeters of source and drain.
    pub(super) diffusions: [Diffusion; 2],
    /// Number of fingers.
    pub(super) fingers: f64,
    /// Threshold without bias, with the sign of an n-channel transistor.
    pub(super) threshold: f64,
    /// Effective size of one finger in metres.
    pub(super) size: [f64; 2],
}

/// Static currents of all fingers in amperes, by `vgs`, `vds` and `vbs`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Currents {
    pub(super) mode: Mode,
    /// The channel as seen from the end that acts as the source.
    pub(super) flowing: Flowing,
    /// From drain to source.
    pub(super) channel: Dual<3>,
    /// From the gate to source, drain and bulk.
    pub(super) gate: [Dual<3>; 3],
    /// The two parts of these for source and drain: into the channel, and where
    /// the gate lies over the diffusions.
    pub(super) gate_to_channel: [f64; 2],
    pub(super) gate_over_ends: [f64; 2],
    /// From source and drain to the bulk, without the junctions.
    pub(super) into_bulk: [Dual<3>; 2],
    /// The parts of these by tunnelling between the bands.
    pub(super) band_to_band: [f64; 2],
    /// Conductance between the gate and the channel in S, if it is used.
    pub(super) to_channel: Dual<3>,
}

impl Laws {
    pub(super) fn new(
        name: &str,
        card: &Card,
        instance: &Instance,
        heating: Heating,
        notes: &mut Notes,
    ) -> SimResult<Self> {
        let setup = Setup::new(name, card, instance, heating, notes)?;
        let diffusions = Diffusion::both(name, card, &setup.size, instance, notes)?;
        let mut junction =
            |end: usize| Junction::new(&setup, &card.junctions[end], &diffusions[end], notes);
        let junctions = [junction(0), junction(1)];
        Ok(Self {
            channel: Channel::new(&setup),
            oxide: Oxide::new(&setup),
            band_to_band: BandToBand::both(&setup),
            junctions,
            channel_charge: ChannelCharge::new(&setup),
            overlaps: Overlap::both(&setup),
            bulk_overlap: card.overlap[2] * setup.size.leff_cv * setup.size.fingers,
            series: diffusions.map(|side| side.conductance()),
            outer: OuterResistance::new(&setup),
            gate: GateResistance::new(&setup, instance, notes),
            body: BodyResistance::new(&setup, instance),
            noise: NoiseLaw::new(&setup),
            diffusions,
            fingers: setup.size.fingers,
            threshold: card.polarity * setup.vth0,
            size: [setup.size.leff, setup.size.weff],
        })
    }

    /// The threshold at a bias, as seen from the end that acts as the source.
    pub(super) fn threshold_at(&self, at: [f64; 3]) -> f64 {
        let (_, [_, vds, vbs]) = Mode::of(at);
        let threshold = &self.channel.threshold;
        threshold.at(&threshold.body(vbs), Dual::constant(vds)).threshold.value
    }

    /// The currents at `vgs`, `vds` and `vbs`.
    pub(super) fn currents(&self, at: [f64; 3]) -> Currents {
        let (mode, seen) = Mode::of(at);
        let [vgs, vds, vbs] = Dual::variables(seen);
        let gate = self.effective_gate(seen[0]).lift([GATE]);
        let flowing = self.channel.at(gate, vds, seen[2]);
        let all = |current: Dual<3>| mode.by_source(current * self.fingers);
        let ends = |[source, drain]: [Dual<3>; 2]| match mode {
            Mode::Forward => [source, drain],
            Mode::Reversed => [drain, source],
        };
        let channel = all(flowing.current);
        let none = Dual::constant(0.0);
        let mut through = [none; 3];
        let [mut gate_to_channel, mut gate_over_ends] = [[0.0; 2]; 2];
        if let Some(oxide) = &self.oxide {
            let inner = oxide.through(&flowing, vgs, vbs);
            let [source, drain] = ends([all(inner.to_source), all(inner.to_drain)]);
            gate_to_channel = [source.value, drain.value];
            let over_source = oxide.edge(0, at[0]) * self.fingers;
            let over_drain = oxide.edge(1, at[0] - at[1]) * self.fingers;
            gate_over_ends = [over_source.value, over_drain.value];
            through = [
                source + over_source.lift([GATE]),
                drain + from_drain(over_drain, GATE),
                all(inner.to_bulk),
            ];
        }
        let mut into_bulk = self.tunnelling(at);
        let band_to_band = into_bulk.map(|current| current.value);
        let acting = if mode == Mode::Forward { 1 } else { 0 };
        into_bulk[acting] = into_bulk[acting] + all(flowing.impact);
        Currents {
            mode,
            channel: if mode == Mode::Forward { channel } else { -channel },
            gate: through,
            gate_to_channel,
            gate_over_ends,
            into_bulk,
            band_to_band,
            to_channel: match self.gate.channel_conductance(&flowing) {
                Some(conductance) => mode.by_source(conductance),
                None => none,
            },
            flowing,
        }
    }

    /// The gate voltage without the depletion of the gate.
    fn effective_gate(&self, volts: f64) -> Dual<1> {
        self.channel.gate.effective(Dual::variables([volts])[0])
    }

    /// Band-to-band tunnelling at source and drain.
    fn tunnelling(&self, at: [f64; 3]) -> [Dual<3>; 2] {
        let none = Dual::constant(0.0);
        let [source, drain] = &self.band_to_band;
        if source.is_none() && drain.is_none() {
            return [none; 2];
        }
        let [_, vds, vbs] = Dual::variables(at);
        let at_source = source.as_ref().map_or(none, |law| {
            let gate = from_drain(self.effective_gate(at[0] - at[1]), GATE);
            law.at(-vds, gate, vbs)
        });
        let at_drain = drain
            .as_ref()
            .map_or(none, |law| law.at(vds, self.effective_gate(at[0]).lift([GATE]), vbs - vds));
        [at_source, at_drain].map(|current| current * self.fingers)
    }

    /// Charges on gate, bulk and drain by the channel, by `vgs`, `vds` and
    /// `vbs`, without the overlaps. The source has the rest.
    pub(super) fn charges(&self, at: [f64; 3], currents: &Currents) -> [Dual<3>; 3] {
        let Some(law) = &self.channel_charge else {
            return [Dual::constant(0.0); 3];
        };
        let (mode, seen) = Mode::of(at);
        let [_, vds, vbs] = Dual::variables(seen);
        let Charges { gate, bulk, drain } = law.at(&currents.flowing, vds, vbs);
        let [gate, bulk, drain] = [gate, bulk, drain].map(|charge| mode.by_source(charge));
        match mode {
            Mode::Forward => [gate, bulk, drain],
            Mode::Reversed => [gate, bulk, -(gate + bulk + drain)],
        }
    }
}
