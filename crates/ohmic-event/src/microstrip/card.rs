//! Reads the parameters of the strips, whose names and defaults are those of
//! ngspice.

use std::sync::Arc;

use ohmic_base::SimResult;

use super::coupled::CoupledLaw;
use super::dispersion::{Dispersion, Powers};
use super::open::OpenEnd;
use super::{Microstrip, Mode, Pair, PairDispersion, Static, StripLaw, Substrate};
use crate::params::Reader;

/// `mlin` without its `tranmodel`.
pub(crate) fn strip(reader: &mut Reader<'_>) -> SimResult<Microstrip> {
    let length = reader.positive("l", 1e-2)?;
    single(reader, length)
}

/// The strip of `mlin` or before the end that `msopen` stands for.
fn single(reader: &mut Reader<'_>, length: f64) -> SimResult<Microstrip> {
    let laws = [
        Ok(StripLaw::Hammerstad),
        Err("Kirschning and Jansen have no formulas for one strip at rest, and ngspice then \
             takes 50 Ω for every strip; use 0, 2 or 3"),
        Ok(StripLaw::Wheeler),
        Ok(StripLaw::Schneider),
    ];
    let law = reader.choice("model", laws)?;
    let dispersion = reader.choice("disp", Dispersion::ALL.map(Ok))?;
    let width = reader.positive("w", 1e-3)?;
    let strip = Microstrip::new((law, dispersion), substrate(reader)?, [width, length]);
    if !strip.strip.rest.is_real() {
        return reader.error("the formulas give no impedance for strips of these sizes");
    }
    if dispersion == Dispersion::Kirschning {
        check_range(reader, strip.substrate.permittivity, strip.strip.rest)?;
    }
    Ok(strip)
}

/// Refuses strips on a substrate that slows waves too little for the impedance of
/// Kirschning and Jansen.
fn check_range(reader: &Reader<'_>, permittivity: f64, rest: Static) -> SimResult<()> {
    if permittivity <= rest.effective || Powers::cover(rest.effective) {
        return Ok(());
    }
    reader.error(format!(
        "with `disp=0` the impedance of Kirschning and Jansen has a value only for an effective \
         permittivity above 1.021, and this strip has {:.4}; use another `disp`",
        rest.effective
    ))
}

/// The even and the odd wave of `cpmlin` without its `tranmodel`.
pub(crate) fn pair(reader: &mut Reader<'_>) -> SimResult<[Mode; 2]> {
    let missing = "has no formulas for two strips, and ngspice then computes nothing from their \
                   sizes; use 0 or 1";
    let laws = [Ok(CoupledLaw::Hammerstad), Ok(CoupledLaw::Kirschning), Err(missing), Err(missing)];
    let law = reader.choice("model", laws)?;
    // The others know one strip only. As in ngspice, they change nothing.
    let dispersion = reader.choice("disp", Dispersion::ALL.map(Ok))?;
    let dispersion = match dispersion {
        Dispersion::Kirschning => PairDispersion::Kirschning,
        Dispersion::Getsinger => PairDispersion::Getsinger,
        _ => {
            reader.warn(
                "`disp` has formulas for two strips with the values 0 and 4 only, so the waves \
                 are the same at every frequency",
            );
            PairDispersion::None
        }
    };
    let sizes =
        [reader.positive("w", 1e-3)?, reader.positive("s", 1e-3)?, reader.positive("l", 1.0)?];
    let pair = Arc::new(Pair::new((law, dispersion), substrate(reader)?, sizes));
    if !pair.rest.iter().all(Static::is_real) {
        return reader.error("the formulas give no impedance for strips of these sizes");
    }
    if dispersion == PairDispersion::Kirschning {
        check_range(reader, pair.substrate.permittivity, pair.alone)?;
    }
    Ok([0, 1].map(|index| Mode { pair: Arc::clone(&pair), index }))
}

/// `msopen`: the strip, and the formula for its end.
pub(crate) fn end(reader: &mut Reader<'_>) -> SimResult<(Microstrip, OpenEnd)> {
    let unknown = "neither the manual of ngspice nor a paper that it names says what this value \
                   means; use 0 or 1";
    let laws = [Ok(OpenEnd::Kirschning), Ok(OpenEnd::Hammerstad), Err(unknown)];
    let law = reader.choice("msopen_model", laws)?;
    reader.ignore(&["tand", "rho", "d"]);
    Ok((single(reader, 1.0)?, law))
}

fn substrate(reader: &mut Reader<'_>) -> SimResult<Substrate> {
    let permittivity = reader.number("er", 9.8)?;
    if permittivity < 1.0 {
        return reader.error(format!("`er` is {permittivity}, but it is at least 1"));
    }
    Ok(Substrate {
        permittivity,
        height: reader.positive("h", 1e-3)?,
        thickness: reader.not_negative("t", 35e-6)?,
        loss_tangent: reader.not_negative("tand", 2e-4)?,
        resistivity: reader.not_negative("rho", 0.022e-6)?,
        roughness: reader.not_negative("d", 0.15e-6)?,
    })
}
