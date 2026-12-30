//! Currents over voltages, on straight lines between the points of a table.

use ohmic_models::kit::Dual;

/// Points that are closer than this are moved apart, so that a jump in a table has a slope.
const APART: f64 = 1e-6;

/// The current into the pin over the voltage from a rail to the pin.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Curve {
    points: Vec<(f64, f64)>,
}

impl Curve {
    /// From the rows of a table. Those `over_supply` count the voltage from the pin to the rail.
    pub(crate) fn new(rows: &[(f64, f64)], over_supply: bool) -> Self {
        let mut points: Vec<(f64, f64)> = Vec::with_capacity(rows.len());
        let mut add = |v: f64, i: f64| match points.last() {
            Some(&(before, same)) if v <= before + APART => {
                if same != i {
                    points.push((before + APART, i));
                }
            }
            _ => points.push((v, i)),
        };
        if over_supply {
            rows.iter().rev().for_each(|(v, i)| add(-v, *i));
        } else {
            rows.iter().for_each(|(v, i)| add(*v, *i));
        }
        Self { points }
    }

    /// The current with its derivative by the voltage. Beyond the table the last line goes on,
    /// unless its current falls there while the voltage rises. That would be a source of energy
    /// without an end.
    pub(crate) fn at(&self, v: f64) -> Dual<1> {
        let last = self.points.len().saturating_sub(1);
        let next = self.points.partition_point(|(x, _)| *x <= v);
        let (from, to) = match (
            self.points.get(next.clamp(1, last.max(1)) - 1),
            self.points.get(next.clamp(1, last.max(1))),
        ) {
            (Some(from), Some(to)) => (*from, *to),
            (Some(only), None) => return Dual::constant(only.1),
            _ => return Dual::constant(0.0),
        };
        let slope = (to.1 - from.1) / (to.0 - from.0);
        let is_outside = next == 0 || next > last;
        if is_outside && slope < 0.0 {
            return Dual::constant(if next == 0 { from.1 } else { to.1 });
        }
        // From the nearer end, so that the current at a point is that of the table.
        let near = if v - from.0 < to.0 - v { from } else { to };
        Dual { value: near.1 + slope * (v - near.0), slope: [slope] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(curve: &Curve, v: f64) -> (f64, f64) {
        let Dual { value, slope } = curve.at(v);
        (value, slope[0])
    }

    #[test]
    fn a_curve_goes_through_its_points_and_on_beyond_them() {
        let curve = Curve::new(&[(-1.0, -2.0), (0.0, 0.0), (2.0, 1.0)], false);
        assert_eq!(pair(&curve, -1.0), (-2.0, 2.0));
        assert_eq!(pair(&curve, -0.5), (-1.0, 2.0));
        assert_eq!(pair(&curve, 0.0), (0.0, 0.5));
        assert_eq!(pair(&curve, 2.0), (1.0, 0.5));
        assert_eq!(pair(&curve, 4.0), (2.0, 0.5));
        assert_eq!(pair(&curve, -2.0), (-4.0, 2.0));
        assert_eq!(pair(&Curve::default(), 1.0), (0.0, 0.0));
    }

    #[test]
    fn a_falling_end_becomes_flat() {
        let curve = Curve::new(&[(0.0, 0.0), (1.0, 3.0), (2.0, 2.0)], false);
        assert_eq!(pair(&curve, 5.0), (2.0, 0.0));
        assert_eq!(pair(&curve, 1.5), (2.5, -1.0));
    }

    #[test]
    fn a_table_over_the_supply_is_turned_round() {
        // 1 V below the supply the pull-up delivers 50 mA, which flow out of the pin.
        let curve = Curve::new(&[(-1.0, 0.1), (0.0, 0.0), (1.0, -0.05)], true);
        assert_eq!(pair(&curve, -1.0), (-0.05, 0.05));
        assert_eq!(pair(&curve, 1.0), (0.1, 0.1));
    }

    #[test]
    fn a_jump_has_a_slope() {
        let curve = Curve::new(&[(0.0, 0.0), (0.0, 1.0), (1.0, 2.0)], false);
        assert!((pair(&curve, 1e-6).0 - 1.0).abs() < 1e-9);
        assert!(pair(&curve, 0.5e-6).1 > 0.9e6);
    }
}
