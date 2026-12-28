//! What the device needs from each of the models.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{Dual, Reader};

use super::instance::Instance;
use super::nodes::{Contact, Shape};
use crate::common::Notes;

/// Where a model evaluates its equations: voltages as seen from the end that
/// acts as the source, with the sign of an n-channel transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Point {
    /// Of gate, drain, body and substrate.
    pub(super) volts: [f64; 4],
    /// From the body to the acting source and drain, at their junctions.
    pub(super) junctions: [f64; 2],
    /// Rise of the temperature in kelvin.
    pub(super) rise: f64,
    /// The control for the rise is multiplied by it, as the voltages are.
    pub(super) polarity: f64,
    pub(super) is_reversed: bool,
    pub(super) contact: Contact,
    /// Voltage of the outer contact of the body, where it goes through a
    /// resistance that depends on the bias.
    pub(super) contact_voltage: Option<f64>,
    /// Whether charges are needed.
    pub(super) stores: bool,
}

impl Point {
    /// The voltages as independent variables, before the temperature.
    pub(super) fn core(&self) -> [Dual<5>; 4] {
        let [gate, drain, body, substrate] = self.volts;
        let [gate, drain, body, substrate, _] =
            Dual::variables([gate, drain, body, substrate, self.rise]);
        [gate, drain, body, substrate]
    }

    /// Those of the junctions.
    pub(super) fn junctions(&self) -> [Dual<3>; 2] {
        let [to_source, to_drain] = self.junctions;
        let [to_source, to_drain, _] = Dual::variables([to_source, to_drain, self.rise]);
        [to_source, to_drain]
    }
}

/// Charges in coulombs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stored {
    /// At gate, acting drain, body and substrate. The acting source has the rest.
    pub(super) nodes: [Dual<5>; 4],
    /// Of the junctions of the acting source and drain, at the body.
    pub(super) junctions: [Dual<3>; 2],
    /// Of the channel alone.
    pub(super) channel: f64,
}

/// Currents in amperes. The slopes of those with five are by the voltages of
/// gate, drain, body and substrate and by the temperature; those of the others
/// by the voltages of both junctions and by the temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Evaluation {
    pub(super) threshold: f64,
    /// From the acting drain to the acting source, and the power that it heats
    /// the transistor with.
    pub(super) current: Dual<5>,
    pub(super) power: Dual<5>,
    /// The same way through the parasitic bipolar transistor.
    pub(super) bipolar: Dual<3>,
    /// From the body to the acting source and drain.
    pub(super) junctions: [Dual<3>; 2],
    /// From the acting source and drain to the body.
    pub(super) surface: [Dual<5>; 2],
    /// From the acting drain to the body by impact ionisation. The second one
    /// has no value but the slopes that the first one cannot have.
    pub(super) impact: Dual<5>,
    pub(super) impact_by_bipolar: Dual<3>,
    /// From the gate to the acting source, the acting drain and the body.
    pub(super) tunnelling: [Dual<5>; 3],
    /// From the body to its contact where that depends on the bias. The last
    /// slope is by the voltage of the contact.
    pub(super) contact: Option<Dual<6>>,
    pub(super) charges: Option<Stored>,
}

impl Evaluation {
    /// The current that leaves the acting drain into the transistor.
    pub(super) fn leaving_drain(&self) -> f64 {
        self.current.value + self.bipolar.value - self.junctions[1].value
            + self.impact.value
            + self.surface[1].value
    }
}

/// The noise of the channel.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChannelNoise {
    /// Conductance in siemens with the same thermal noise.
    pub(super) thermal: f64,
    /// How the noise of the resistance at the acting source grows by its
    /// conductance, in 1/S.
    pub(super) by_source: f64,
    /// Density at 1 Hz in A²/Hz and its exponent.
    pub(super) flicker: f64,
    pub(super) exponent: f64,
    /// Factors on the shot noise of the junctions at the acting source and drain.
    pub(super) junctions: [f64; 2],
    /// Whether the resistances of the body and tunnelling through the gate make
    /// noise.
    pub(super) more: bool,
}

/// Quantities that only some models have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Query {
    /// Voltage at which the current saturates.
    Saturation,
}

/// One transistor at the ambient temperature. Ends are numbered with the source
/// first. Whatever is not said otherwise is of all fingers together.
pub(super) trait Law: Clone + std::fmt::Debug + Send + Sync + 'static {
    type Card: Clone + std::fmt::Debug + Send + Sync + 'static;
    /// What [`Self::noise`] and [`Self::gate_channel`] need besides the currents.
    type Details;

    fn read(instance: &str, card: &ModelCard) -> SimResult<Self::Card>;
    /// Reads the card with `reader`, which then knows its parameters.
    fn parse(reader: &mut Reader<'_>, card: &ModelCard) -> SimResult<()>;
    fn polarity(card: &Self::Card) -> f64;

    /// `notes` collects values that are replaced.
    fn new(
        name: &str,
        card: &Self::Card,
        instance: &Instance,
        notes: &mut Notes,
    ) -> SimResult<Self>;

    fn shape(&self) -> Shape;
    /// Threshold voltage without bias.
    fn threshold(&self, card: &Self::Card) -> f64;
    fn evaluate(&self, card: &Self::Card, point: &Point) -> (Evaluation, Self::Details);

    /// Charge of the overlap with an end, at `volts` from the gate to it.
    fn overlap(&self, end: usize, volts: Dual<1>) -> Dual<1>;
    /// Capacitance between gate and substrate in farads.
    fn overlap_of_substrate(&self, card: &Self::Card) -> f64;
    /// Charge between an end and the substrate at `volts` between them.
    fn back(&self, card: &Self::Card, end: usize, volts: Dual<1>) -> Dual<1>;

    /// Conductance in series with an end, by the voltages of gate and body above
    /// it and by the temperature.
    fn series(&self, card: &Self::Card, end: usize, volts: [f64; 2], rise: Option<f64>) -> Dual<3>;
    /// Conductance of the gate, and that from the gate to the channel.
    fn gate(&self) -> f64;
    fn gate_channel(&self, details: &Self::Details) -> Dual<5>;
    /// Conductances of the contact of the body, and from the body to the
    /// junctions of both ends.
    fn body(&self) -> (f64, [f64; 2]);
    /// Current from the gate to the contact of the body, by the voltage between
    /// them and by the temperature.
    fn through_contact(&self, card: &Self::Card, volts: Dual<2>, rise: Option<f64>) -> Dual<2>;
    /// Thermal resistance in K/W and capacitance in J/K.
    fn heat(&self) -> [f64; 2];

    fn noise(
        &self,
        card: &Self::Card,
        details: &Self::Details,
        evaluation: &Evaluation,
        rise: f64,
    ) -> ChannelNoise;
    fn query(&self, details: &Self::Details, name: Query) -> f64;
}
