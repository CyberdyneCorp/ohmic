//! Total noise from its spectrum.

use ohmic_results::{Quantity, Table, TableInfo, Variable, raw::INTEGRATED_NOISE};

/// The square root of the integral of the squared densities, for every column
/// of a noise table. ngspice puts these totals into a plot of their own.
pub(crate) fn totals(spectrum: &Table) -> Table {
    let frequencies = spectrum.columns.first().map_or(&[][..], Vec::as_slice);
    let (variables, columns) = spectrum
        .info
        .variables
        .iter()
        .zip(&spectrum.columns)
        .skip(1)
        .map(|(variable, densities)| {
            let name = variable.name.replace("_spectrum", "_total");
            let power: Vec<f64> = densities.iter().map(|density| density * density).collect();
            let total = integral(frequencies, &power).sqrt();
            (Variable { name, quantity: Quantity::Voltage }, vec![total])
        })
        .unzip();
    let info = TableInfo {
        analysis: INTEGRATED_NOISE,
        title: spectrum.info.title.clone(),
        complex: false,
        variables,
    };
    Table { info, columns, complete: spectrum.complete }
}

/// Integrates between points that lie on straight lines in a double
/// logarithmic plot, which is exact for white and for flicker noise.
fn integral(frequencies: &[f64], power: &[f64]) -> f64 {
    let pairs = frequencies.windows(2).zip(power.windows(2));
    pairs
        .map(|(f, s)| {
            let (width, ratio) = (f[1] - f[0], (f[1] / f[0]).ln());
            let order = (s[1] / s[0]).ln() / ratio;
            if !order.is_finite() {
                return (s[0] + s[1]) / 2.0 * width;
            }
            // The integral of s0 (f/f0)^order. The function (e^x - 1)/x stays
            // exact when the order is close to -1.
            let x = (order + 1.0) * ratio;
            let factor = if x == 0.0 { 1.0 } else { x.exp_m1() / x };
            s[0] * f[0] * ratio * factor
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_flicker_noise_integrate_exactly() {
        let frequencies = [1.0, 10.0, 200.0];
        let close = |a: f64, b: f64| assert!((a / b - 1.0).abs() < 1e-14, "{a} {b}");
        close(integral(&frequencies, &[4.0; 3]), 4.0 * 199.0);
        close(integral(&frequencies, &frequencies.map(|f| 3.0 / f)), 3.0 * 200_f64.ln());
        close(integral(&frequencies, &frequencies.map(|f| f * f)), (200_f64.powi(3) - 1.0) / 3.0);
        assert_eq!(integral(&frequencies, &[0.0; 3]), 0.0);
    }
}
