//! One transistor of BSIMSOI 4.4 as the shared device sees it.
//!
//! How the parts add up is derived from `b4soild.c` of BSIMSOI 4.4 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{Dual, Heating, Reader, device_error};

use super::super::instance::Instance;
use super::super::law::{ChannelNoise, Evaluation, Law, Point, Query};
use super::super::nodes::{Contact, Shape};
use super::card::{Card, most_doping};
use super::channel::Channel;
use super::film::Seen;
use super::fixed::Fixed;
use super::leakage::{Acting, Leakage};
use super::noise::Operating;
use super::older::PARTLY;
use super::size::Size;
use super::thermal::Thermal;
use super::threshold::{D, Setup};
use super::tunnel::Tunnelling;
use crate::common::Notes;
use crate::version::{Family, Soi};

/// A transistor at the ambient temperature.
#[derive(Clone, Debug)]
pub(in crate::soi) struct Model {
    pub(super) size: Size,
    pub(super) fixed: Fixed,
    /// At the ambient temperature.
    pub(super) thermal: Thermal,
    pub(super) heating: Heating,
    depletion: i32,
    gate: i32,
    /// Extra areas between the body and the gate or the substrate in m².
    areas: [f64; 3],
    pub(super) no_bipolar: bool,
    pub(super) is_heated: bool,
    /// Conductances in siemens of source and drain, and from the body to the
    /// junctions of source and drain.
    sheet: [f64; 2],
    body: [f64; 2],
    shape: Shape,
}

/// What the current depends on, kept for the noise.
#[derive(Clone, Copy, Debug)]
pub(in crate::soi) struct Details {
    pub(super) channel: Channel,
    /// Voltage of the gate.
    pub(super) gate: f64,
}

impl Model {
    pub(super) fn setup<'a>(
        &'a self,
        card: &'a Card,
        thermal: &'a Thermal,
        contact: Contact,
    ) -> Setup<'a> {
        Setup {
            card,
            size: &self.size,
            fixed: &self.fixed,
            thermal,
            depletion: self.depletion,
            contacted: contact != Contact::None,
        }
    }
}

fn is_older(card: &ModelCard) -> bool {
    Family::of(card) == Some(Family::Soi(Soi::Partly))
}

/// Which of the films `soimod=3` picks: partly, dynamically or fully depleted.
fn depletion(card: &Card, instance: &Instance, chosen: i32) -> i32 {
    if chosen != 3 {
        return chosen;
    }
    use crate::common::constants::{CHARGE, SILICON};
    let c = &card.plain;
    let thickness = if card.laws.material { c.etsi } else { c.tsi };
    let doping = card.scales.nch.base * (1.0 + card.scales.lpe0.base / instance.channel.length);
    let charge = CHARGE * doping * 1e6 * thickness;
    let least = 0.8 - 0.5 * charge * thickness / SILICON + c.vbsa;
    if least > c.vbs0fd {
        2
    } else if least < c.vbs0pd {
        0
    } else {
        1
    }
}

impl Law for Model {
    type Card = Card;
    type Details = Details;

    fn read(instance: &str, card: &ModelCard) -> SimResult<Card> {
        if is_older(card) {
            Card::read_older(instance, card, &PARTLY)
        } else {
            Card::read(instance, card)
        }
    }

    fn parse(reader: &mut Reader<'_>, card: &ModelCard) -> SimResult<()> {
        if is_older(card) {
            PARTLY.name(reader)
        } else {
            Card::parse(reader, &card.kind).map(|_| ())
        }
    }

    fn polarity(card: &Card) -> f64 {
        card.polarity
    }

    fn new(name: &str, card: &Card, instance: &Instance, notes: &mut Notes) -> SimResult<Self> {
        let heating = instance.temperature.heating(name, card.nominal)?;
        let mut size = Size::new(name, card, instance)?;
        size.correct(card, notes);
        let chosen = instance.choices.depletion.unwrap_or(card.laws.depletion);
        if card.laws.depletion == 2 && card.scales.nch.base >= most_doping(&card.laws, &card.plain)
        {
            let message = format!(
                "`nch` is set to {:e}, the most that `soimod=2` can deplete in this film",
                card.scales.nch.base
            );
            notes.add("nch", message);
        }
        let thermal = Thermal::new(card, &size, Dual::constant(heating.actual), heating.nominal);
        for (what, value) in [
            ("mobility", thermal.mobility.value),
            ("saturation velocity", thermal.velocity.value),
            ("potential of the surface", thermal.potential.value),
        ] {
            if !(value > 0.0 && value.is_finite()) {
                let message = format!("the {what} at this temperature is not above zero");
                return Err(device_error(name, message));
            }
        }
        let fixed = Fixed::new(card, &size, instance, &thermal);
        let depletion = depletion(card, instance, chosen);
        let gate = instance.choices.gate.unwrap_or(card.laws.gate);
        let has_body = instance.choices.body.unwrap_or(card.laws.body) == 1 && depletion != 2;
        let squares = [instance.junctions.source_squares, instance.junctions.drain_squares];
        let sheet = squares.map(|squares| {
            let ohms = card.plain.rsh * squares.unwrap_or(1.0);
            if ohms > 0.0 { 1.0 / ohms } else { 0.0 }
        });
        let c = &instance.contacts;
        let [resistance, _] = instance.thermal(card.heat);
        let is_heated = card.laws.heats && resistance != 0.0;
        Ok(Self {
            shape: Shape {
                series: [sheet[1] > 0.0, sheet[0] > 0.0],
                depleted: depletion == 2,
                contact_by_bias: false,
                contact: card.plain.rbody != 0.0 || card.plain.rbsh != 0.0,
                heated: is_heated,
                shows_temperature: instance.shows_temperature,
                gate,
                body: has_body,
            },
            body: [0, 1].map(|end: usize| {
                let ohms = instance.body_resistances[end].unwrap_or(card.body_resistances[end]);
                if ohms < 1e-3 { 1e3 } else { card.plain.gbmin + 1.0 / ohms }
            }),
            size,
            fixed,
            thermal,
            heating,
            depletion,
            gate,
            areas: [c.gate_area, c.opposite_area, c.substrate_area],
            no_bipolar: instance.no_bipolar,
            is_heated,
            sheet,
        })
    }

    fn shape(&self) -> Shape {
        self.shape
    }

    fn threshold(&self, card: &Card) -> f64 {
        card.polarity * self.fixed.long.threshold
    }

    fn evaluate(&self, card: &Card, point: &Point) -> (Evaluation, Details) {
        let heated;
        let thermal = if self.is_heated {
            let kelvin = Dual { value: self.heating.actual + point.rise, slope: [point.polarity] };
            heated = Thermal::new(card, &self.size, kelvin, self.heating.nominal);
            &heated
        } else {
            &self.thermal
        };
        let setup = self.setup(card, thermal, point.contact);
        let [gate, drain, body, substrate] = point.core();
        let seen = Seen { gate: setup.depleted_gate(gate), drain, body, substrate };
        let channel = setup.channel(seen);
        let order = if point.is_reversed { [1, 0] } else { [0, 1] };
        let acting = Acting {
            ends: order.map(|index: usize| &self.fixed.ends[index]),
            factors: order.map(|index: usize| &thermal.junctions[index]),
            volts: point.junctions(),
        };
        let raw = [gate, gate - drain];
        let Tunnelling { ends, body: to_body } = setup.tunnelling(&channel, raw, acting.ends);
        let leakage = if self.depletion == 2 {
            Leakage::NONE
        } else {
            let gates = [seen.gate, setup.depleted_gate(raw[1])];
            setup.leakage(&channel, gates, &acting, self.no_bipolar)
        };
        let fingers = self.size.d.fingers;
        let all = |flow: D| flow * fingers;
        let mut result = Evaluation {
            threshold: channel.threshold.voltage.value,
            current: all(channel.current),
            power: all(channel.current) * drain,
            bipolar: leakage.bipolar * fingers,
            junctions: leakage.junctions.map(|current| current * fingers),
            surface: leakage.surface.map(all),
            impact: all(leakage.impact),
            impact_by_bipolar: leakage.by_bipolar * fingers,
            tunnelling: [ends[0], ends[1], to_body].map(all),
            contact: None,
            charges: None,
        };
        if point.stores {
            let charges = setup.charges(&channel, gate, self.areas);
            let junctions = [0, 1].map(|index: usize| {
                if self.depletion == 2 {
                    return Dual::constant(0.0);
                }
                let diffusion = leakage.diffusion[index];
                let volts = acting.volts[index];
                setup.junction_charge(acting.ends[index], volts, diffusion, self.heating.nominal)
            });
            result.charges = Some(super::super::law::Stored {
                nodes: [charges.gate, charges.drain, charges.body, charges.substrate],
                junctions,
                channel: charges.channel.value,
            });
        }
        (result, Details { channel, gate: gate.value })
    }

    fn overlap(&self, end: usize, volts: Dual<1>) -> Dual<1> {
        let [fixed, lightly_doped] = self.fixed.ends[end].overlap;
        let layer =
            crate::common::LightlyDoped { farads: lightly_doped, scale: self.size.p.ckappa };
        (volts * fixed + layer.smooth_charge(volts)) * self.size.d.fingers
    }

    fn overlap_of_substrate(&self, card: &Card) -> f64 {
        card.checked(card.plain.cgeo) * self.size.d.charge_length * self.size.d.fingers
    }

    fn back(&self, card: &Card, end: usize, volts: Dual<1>) -> Dual<1> {
        self.fixed.back.charge(&self.fixed.ends[end], card.polarity, volts)
    }

    fn series(&self, card: &Card, end: usize, volts: [f64; 2], rise: Option<f64>) -> Dual<3> {
        let sheet = self.sheet[end];
        if !card.laws.outer_resistance {
            return Dual::constant(sheet);
        }
        let heated;
        let thermal = match rise.filter(|_| self.is_heated) {
            Some(rise) => {
                let kelvin = Dual { value: self.heating.actual + rise, slope: [card.polarity] };
                heated = Thermal::new(card, &self.size, kelvin, self.heating.nominal);
                &heated
            }
            None => &self.thermal,
        };
        let p = &self.size.p;
        let [gate, body, _] = Dual::<3>::variables([volts[0], volts[1], 0.0]);
        let [variable, least] = thermal.outer[end].map(|ohms| ohms.lift::<3>([2]));
        let above = gate - self.fixed.end_flat_band;
        let above = (above + (above.square() + 1e-4).sqrt()) * 0.5;
        let bend = (above * p.prwg + 1.0).recip() - body * p.prwb;
        let ohms = least + variable * (bend + (bend.square() + 0.01).sqrt()) * 0.5;
        sheet / (ohms * sheet + 1.0)
    }

    fn gate(&self) -> f64 {
        self.fixed.gate
    }

    fn gate_channel(&self, details: &Details) -> D {
        let p = &self.size.p;
        let by_gain = details.channel.gain * (p.xrcrg2 * self.thermal.voltage.value);
        let inner = (by_gain + details.channel.per_volt) * (p.xrcrg1 * self.size.d.fingers);
        if self.gate == 2 { inner * self.fixed.gate / (inner + self.fixed.gate) } else { inner }
    }

    fn body(&self) -> (f64, [f64; 2]) {
        let [own, contact] = self.fixed.body;
        let ohms = if own < 1e-3 { contact.max(1e-3) } else { own + contact };
        (1.0 / ohms, self.body)
    }

    fn through_contact(&self, card: &Card, volts: Dual<2>, rise: Option<f64>) -> Dual<2> {
        let area = self.areas[1];
        if area <= 0.0 || self.depletion == 2 || !card.laws.body_tunnel {
            return Dual::constant(0.0);
        }
        // Its slope by the temperature is left out, as in the original.
        let heated;
        let thermal = match rise.filter(|_| self.is_heated) {
            Some(rise) => {
                let kelvin = Dual::constant(self.heating.actual + rise);
                heated = Thermal::new(card, &self.size, kelvin, self.heating.nominal);
                &heated
            }
            None => &self.thermal,
        };
        self.setup(card, thermal, Contact::Wire).through_contact(volts, area)
    }

    fn heat(&self) -> [f64; 2] {
        self.fixed.heat
    }

    fn noise(
        &self,
        card: &Card,
        details: &Details,
        evaluation: &Evaluation,
        rise: f64,
    ) -> ChannelNoise {
        let kelvin = self.heating.actual + rise;
        let heated = Thermal::new(card, &self.size, Dual::constant(kelvin), self.heating.nominal);
        let setup = self.setup(card, &heated, Contact::None);
        let [gm, gds, gmbs, ..] = evaluation.current.slope;
        let [by_source, by_drain, _] = evaluation.bipolar.slope;
        let at = Operating {
            charge: evaluation.charges.as_ref().map_or(0.0, |charges| charges.channel),
            current: evaluation.leaving_drain(),
            conductances: [gm, gds - by_drain, gmbs + by_source + by_drain],
            kelvin,
            gate: details.gate,
            ambient: [self.heating.actual, self.thermal.velocity.value],
        };
        setup.noise(&details.channel, &at)
    }

    fn query(&self, details: &Details, name: Query) -> f64 {
        match name {
            Query::Saturation => details.channel.saturation.value,
        }
    }
}
