//! What a transistor cannot be made of.
//!
//! The conditions are those of `b4check.c` of BSIM4 4.8.3 of the UC Berkeley
//! BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::instance::Instance;
use super::setup::Setup;

/// Fails when a parameter has a value for which the equations do not hold.
pub(super) fn check(name: &str, setup: &Setup<'_>, instance: &Instance) -> SimResult<()> {
    let fault = channel(setup).or_else(|| transport(setup)).or_else(|| layout(setup, instance));
    match fault {
        None => Ok(()),
        Some(fault) => Err(device_error(name, fault)),
    }
}

/// The first of the conditions that is broken.
fn first(broken: &[(bool, &'static str)]) -> Option<&'static str> {
    broken.iter().find(|(broken, _)| *broken).map(|(_, message)| *message)
}

fn not_above_zero(value: f64) -> bool {
    value.is_nan() || value <= 0.0
}

fn channel(setup: &Setup<'_>) -> Option<&'static str> {
    let (p, size) = (&setup.p, &setup.size);
    first(&[
        (not_above_zero(p.xj), "`xj` must be above zero"),
        (not_above_zero(p.nsub), "`nsub` must be above zero"),
        (p.ngate < 0.0 || p.ngate > 1e25, "`ngate` must be between 0 and 1e25"),
        (p.lpe0 < -size.leff, "`lpe0` is below minus the effective length"),
        (p.lpeb < -size.leff, "`lpeb` is below minus the effective length"),
        (p.dvt1 < 0.0, "`dvt1` must be zero or more"),
        (p.dvt1w < 0.0, "`dvt1w` must be zero or more"),
        (p.dsub < 0.0, "`dsub` must be zero or more"),
        (p.drout < 0.0, "`drout` must be zero or more"),
        (p.w0 == -size.weff, "`w0` must differ from minus the effective width"),
        (p.b1 == -size.weff, "`b1` must differ from minus the effective width"),
        (p.clc < 0.0, "`clc` must be zero or more"),
        (not_above_zero(setup.physical), "`eot` leaves no physical oxide"),
        (!setup.vth0.is_finite(), "the threshold is not a finite number"),
    ])
}

fn transport(setup: &Setup<'_>) -> Option<&'static str> {
    let (p, choices) = (&setup.p, &setup.card.choices);
    let bulk = choices.bulk_current;
    let gate = choices.gate_current != 0;
    first(&[
        (not_above_zero(setup.mobility), "the mobility at this temperature must be above zero"),
        (
            not_above_zero(setup.velocity),
            "the saturation velocity at this temperature must be above zero",
        ),
        (p.delta < 0.0, "`delta` must be zero or more"),
        (not_above_zero(p.pclm), "`pclm` must be above zero"),
        (p.fprout < 0.0, "`fprout` must be zero or more"),
        (p.pdits < 0.0, "`pdits` must be zero or more"),
        (bulk && not_above_zero(p.nigbinv), "`nigbinv` must be above zero"),
        (bulk && not_above_zero(p.nigbacc), "`nigbacc` must be above zero"),
        (gate && not_above_zero(p.nigc), "`nigc` must be above zero"),
        (gate && not_above_zero(p.poxedge), "`poxedge` must be above zero"),
        (gate && not_above_zero(p.pigcd), "`pigcd` must be above zero"),
    ])
}

fn layout(setup: &Setup<'_>, instance: &Instance) -> Option<&'static str> {
    let card = setup.card;
    let gate = instance.switches.gate.unwrap_or(card.choices.gate) != 0;
    first(&[
        (card.noise.lintnoi > setup.size.leff / 2.0, "`lintnoi` leaves no channel"),
        (gate && setup.size.length <= card.contacts.xgl, "`xgl` leaves no gate"),
    ])
}
