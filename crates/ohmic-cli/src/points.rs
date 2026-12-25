//! Turns the options of `ohmic sweep` into the points to run.

use std::collections::HashSet;

use ohmic_base::{SimError, SimResult};
use ohmic_session::{Session, Spread, Tolerance, Variation, grid, monte_carlo, product};

use crate::args::{SweepArgs, Vary};

/// Every combination of parameter values, corners and random runs, together
/// with the `.step` statements, except for parameters that an option names. Random
/// runs vary fastest, then `--param` in the order given, then `.step`, then
/// corners.
pub(crate) fn build(args: &SweepArgs, session: &Session) -> SimResult<Vec<Variation>> {
    let named = named_parameters(args)?;
    let axes: Vec<(String, Vec<f64>)> =
        args.param.iter().map(|axis| (axis.name.clone(), axis.values.clone())).collect();
    let steps = session.step_points_except(|name| named.contains(name))?;
    let no_steps = steps.iter().all(Variation::is_nominal);
    if axes.is_empty() && no_steps && args.corner.is_empty() && args.monte_carlo.is_none() {
        return Err(SimError::Request(
            "nothing to sweep; use --param, --corner or --monte-carlo, or `.step` in the netlist"
                .to_owned(),
        ));
    }
    let mut points = product(&grid(&axes)?, &steps)?;
    if let Some(runs) = args.monte_carlo {
        let tolerances = args.vary.iter().map(|vary| tolerance(vary, session));
        let tolerances = tolerances.collect::<SimResult<Vec<Tolerance>>>()?;
        points = product(&monte_carlo(&tolerances, runs as usize, args.seed)?, &points)?;
    }
    if !args.corner.is_empty() {
        let corner = |corner: &crate::args::Corner| Variation {
            name: Some(corner.name.clone()),
            ..Variation::of_parameters(corner.parameters.clone())
        };
        points = product(&points, &args.corner.iter().map(corner).collect::<Vec<_>>())?;
    }
    Ok(points)
}

/// The parameters that options set. Two options for one parameter would leave
/// it unclear which wins, so that is an error. Corners may share theirs.
fn named_parameters(args: &SweepArgs) -> SimResult<HashSet<String>> {
    let corners: HashSet<&String> =
        args.corner.iter().flat_map(|corner| &corner.parameters).map(|(name, _)| name).collect();
    let axes = args.param.iter().map(|axis| &axis.name);
    let mut named = HashSet::new();
    for name in axes.chain(args.vary.iter().map(|vary| &vary.name)).chain(corners) {
        if !named.insert(name.clone()) {
            return Err(SimError::Request(format!("`{name}` is set by more than one option")));
        }
    }
    Ok(named)
}

fn tolerance(vary: &Vary, session: &Session) -> SimResult<Tolerance> {
    let Vary { name, gaussian, width, relative } = vary;
    let Some(&nominal) = session.deck().parameters.get(name) else {
        return Err(SimError::Request(format!("the netlist has no parameter `{name}`")));
    };
    if *relative && nominal == 0.0 {
        return Err(SimError::Request(format!(
            "`{name}` is 0, so a spread in percent would not change it; give an absolute width"
        )));
    }
    let width = if *relative { width * nominal.abs() } else { *width };
    let spread = if *gaussian { Spread::Gaussian(width) } else { Spread::Uniform(width) };
    Ok(Tolerance { parameter: name.clone(), nominal, spread })
}
