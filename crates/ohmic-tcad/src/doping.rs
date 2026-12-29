//! Doping profiles.

use crate::card::Card;
use crate::names::FILE_NUMBERS;

/// How a profile falls off outside its constant part.
#[derive(Clone, Debug, PartialEq)]
enum Fall {
    Uniform,
    Linear,
    Gaussian,
    Exponential,
    ErrorFunction,
    /// Distances from the constant part and concentrations there, from a file.
    Points(Vec<[f64; 2]>),
}

/// How a profile goes on beside the constant part, in two dimensions.
#[derive(Clone, Debug, PartialEq)]
enum Beside {
    /// The same at every point with the same distance from the constant part.
    Rotated,
    /// This factor.
    Factor(Fall),
}

/// One `doping` card. Lengths are in um and concentrations in 1/cm3.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Profile {
    fall: Fall,
    beside: Beside,
    /// Positive for donors.
    peak: f64,
    /// Where it is constant, along x and along y. A missing end of a uniform profile is that of
    /// the mesh.
    limits: [[Option<f64>; 2]; 2],
    /// How far outside the constant part the peak is.
    location: f64,
    length: f64,
    /// The axis of the profile, 0 for x, and the ratio of the lengths beside it.
    axis: usize,
    ratio: f64,
    /// The domains it is for, if not all.
    pub(crate) domains: Option<Vec<f64>>,
}

impl Profile {
    /// Reads a `doping` card in one dimension. Returns also what has no effect.
    pub(crate) fn read(card: &mut Card) -> Result<(Self, Vec<&'static str>), String> {
        card.flag("x.axis");
        Self::read_first(card, 1)
    }

    /// Reads a `doping` card in two dimensions. Returns also what has no effect.
    pub(crate) fn read_plane(card: &mut Card) -> Result<(Self, Vec<&'static str>), String> {
        let falls = [
            ("lat.unif", Fall::Uniform),
            ("lat.lin", Fall::Linear),
            ("lat.gauss", Fall::Gaussian),
            ("lat.erfc", Fall::ErrorFunction),
            ("lat.exp", Fall::Exponential),
        ];
        let is_rotated = card.flag("lat.rotate") == Some(true);
        let is_chosen = |(name, _): &(&'static str, Fall)| card.flag(name) == Some(true);
        let factors: Vec<Fall> =
            falls.into_iter().filter(is_chosen).map(|(_, fall)| fall).collect();
        let beside = match &factors[..] {
            [] if is_rotated => Some(Beside::Rotated),
            [] => None,
            [fall] if !is_rotated => Some(Beside::Factor(fall.clone())),
            _ => return Err("a doping profile has only one lateral shape".to_owned()),
        };
        let along = ["x.axis", "y.axis"].map(|name| card.flag(name) == Some(true));
        if along == [true, true] {
            return Err("a doping profile has only one axis".to_owned());
        }
        let ratio = card.positive("ratio.lat")?.unwrap_or(1.0);
        let (profile, idle) = Self::read_first(card, 2)?;
        // Without a lateral shape it is the same as along the axis.
        let beside = beside.unwrap_or_else(|| match &profile.fall {
            Fall::Points(_) => Beside::Rotated,
            fall => Beside::Factor(fall.clone()),
        });
        Ok((Self { beside, axis: usize::from(!along[0]), ratio, ..profile }, idle))
    }

    /// Reads all that does not depend on the second dimension.
    fn read_first(card: &mut Card, dimensions: usize) -> Result<(Self, Vec<&'static str>), String> {
        let falls = [
            ("uniform", Fall::Uniform),
            ("linear", Fall::Linear),
            ("gaussian", Fall::Gaussian),
            ("exponential", Fall::Exponential),
            ("erfc", Fall::ErrorFunction),
            ("ascii", Fall::Points(Vec::new())),
        ];
        let is_chosen = |(name, _): &(&'static str, Fall)| card.flag(name) == Some(true);
        let mut chosen = falls.into_iter().filter(is_chosen).map(|(_, fall)| fall);
        let (fall, other) = (chosen.next(), chosen.next());
        if other.is_some() {
            return Err("a doping profile has only one shape".to_owned());
        }
        let mut fall = fall.ok_or(
            "a doping profile needs a shape that is supported: `uniform`, `linear`, `gaussian`, \
             `exponential`, `erfc` or `ascii` with a file",
        )?;
        let mut idle = Vec::new();
        if let Fall::Points(points) = &mut fall {
            *points = read_points(card)?;
            idle = card.without_effect(&["concentration"]);
        }
        let is_acceptor = card.flag("p.type") == Some(true);
        if card.flag("n.type") == Some(true) && is_acceptor {
            return Err("a doping profile is either `n.type` or `p.type`".to_owned());
        }
        // The type gives the sign, whatever sign is written.
        let peak =
            if matches!(fall, Fall::Points(_)) { Some(1.0) } else { card.number("concentration") };
        let peak = peak.ok_or("a doping profile needs `concentration`")?.abs();
        let mut limits = [[None; 2]; 2];
        for (names, limits) in LIMITS.iter().zip(&mut limits).take(dimensions) {
            *limits = names.map(|name| card.place(name));
            if let [Some(low), Some(high)] = *limits
                && low > high
            {
                return Err(format!("`{}` = {low} is above `{}` = {high}", names[0], names[1]));
            }
        }
        let profile = Self {
            fall,
            beside: Beside::Rotated,
            peak: if is_acceptor { -peak } else { peak },
            limits,
            location: card.number("location").unwrap_or(0.0),
            length: card.positive("char.length")?.unwrap_or(1.0),
            axis: 0,
            ratio: 1.0,
            domains: card.list("domains"),
        };
        Ok((profile, idle))
    }

    /// The concentration at `x`, negative for acceptors, on a mesh from `start` to `end`.
    pub(crate) fn at(&self, x: f64, ends: [f64; 2]) -> f64 {
        let outside = distance(x, self.limits[0], ends, self.fall == Fall::Uniform);
        self.peak * self.fall.share(outside, self.location, self.length)
    }

    /// The same at a point of a plane, on a mesh with these ends along each axis.
    pub(crate) fn at_point(&self, point: [f64; 2], ends: [[f64; 2]; 2]) -> f64 {
        let Self { fall, location, length, ratio, .. } = self;
        let across = match &self.beside {
            Beside::Rotated => fall,
            Beside::Factor(factor) => factor,
        };
        let outside = |axis: usize, fall: &Fall| {
            distance(point[axis], self.limits[axis], ends[axis], *fall == Fall::Uniform)
        };
        let (along, beside) = (outside(self.axis, fall), outside(1 - self.axis, across));
        let share = match &self.beside {
            // The distance of a uniform profile is a yes or no along each axis.
            Beside::Rotated if *fall == Fall::Uniform => {
                fall.share(along, *location, *length)
                    * fall.share(beside, location * ratio, *length)
            }
            Beside::Rotated => {
                let distance = along.hypot(beside / ratio);
                fall.share(distance, *location, *length)
            }
            Beside::Factor(factor) => {
                fall.share(along, *location, *length)
                    * factor.share(beside, location * ratio, length * ratio)
            }
        };
        self.peak * share
    }
}

/// The names of the ends of the constant part along x and along y.
const LIMITS: [[&str; 2]; 2] = [["x.low", "x.high"], ["y.low", "y.high"]];

/// How far a place lies outside the constant part of a profile, which `fills` the mesh or not
/// where it has no end.
fn distance(x: f64, [low, high]: [Option<f64>; 2], [start, end]: [f64; 2], fills: bool) -> f64 {
    let (low, high) = if fills {
        (low.unwrap_or(start), high.unwrap_or(end))
    } else {
        // Without one end, the constant part is a point, and without both the centre.
        let first = low.or(high).unwrap_or((start + end) / 2.0);
        (first, high.unwrap_or(first))
    };
    (low - x).max(x - high).max(0.0)
}

impl Fall {
    /// The part of the peak at a distance from the constant part.
    fn share(&self, outside: f64, location: f64, length: f64) -> f64 {
        let distance = (outside - location) / length;
        match self {
            Self::Uniform => f64::from(u8::from(outside <= location.max(0.0))),
            Self::Linear => (1.0 - distance.abs()).max(0.0),
            Self::Gaussian => (-distance * distance).exp(),
            Self::Exponential => (-distance.abs()).exp(),
            Self::ErrorFunction => erfc(distance.abs()),
            Self::Points(points) => interpolate(points, distance.abs()),
        }
    }
}

/// The points of a file, whose first number tells how many there are.
fn read_points(card: &mut Card) -> Result<Vec<[f64; 2]>, String> {
    if card.flag("suprem3") == Some(true) {
        return Err("files of SUPREM-3 are not supported; `ascii` alone reads the number of \
                    points and then a depth in um and a concentration for each"
            .to_owned());
    }
    let name = card.word("infile").ok_or("`ascii` needs the name of a file as `infile`")?;
    let numbers =
        card.list(FILE_NUMBERS).ok_or_else(|| format!("the file `{name}` was not read"))?;
    let (count, rest) = numbers.split_first().ok_or_else(|| format!("`{name}` is empty"))?;
    let points: Vec<[f64; 2]> =
        rest.as_chunks::<2>().0.iter().map(|point| [point[0], point[1].abs()]).collect();
    // ngspice does not mind if there are more.
    if count.fract() != 0.0 || *count < 2.0 || *count > points.len() as f64 {
        return Err(format!(
            "`{name}` begins with {count}, which has to be the number of its points, two or more; \
             {} follow",
            points.len()
        ));
    }
    let points = points[..*count as usize].to_vec();
    if points.windows(2).any(|pair| pair[1][0] <= pair[0][0]) {
        return Err(format!("the depths in `{name}` must increase"));
    }
    Ok(points)
}

/// A line between points. The first line goes on to the left, and the last value to the
/// right, as in ngspice.
fn interpolate(points: &[[f64; 2]], x: f64) -> f64 {
    let after = points.iter().position(|point| point[0] >= x);
    let Some(after) = after else { return points.last().map_or(0.0, |point| point[1]) };
    let [[x0, y0], [x1, y1]] = [points[after.max(1) - 1], points[after.max(1)]];
    (y0 + (y1 - y0) * (x - x0) / (x1 - x0)).max(0.0)
}

/// The complementary error function for `x >= 0`.
fn erfc(x: f64) -> f64 {
    let scale = 2.0 / std::f64::consts::PI.sqrt() * (-x * x).exp();
    if x < 2.5 {
        // erf(x) as a sum of positive terms.
        let (mut term, mut sum) = (x, x);
        for index in 1..60 {
            term *= 2.0 * x * x / f64::from(2 * index + 1);
            sum += term;
        }
        return 1.0 - scale * sum;
    }
    // The continued fraction x + (1/2)/(x + 1/(x + (3/2)/(x + ...))).
    let below = (1..60).rev().fold(x, |rest, index| x + f64::from(index) / 2.0 / rest);
    scale / 2.0 / below
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Profile {
        Profile::read(&mut Card::parse(&format!("doping {text}")).unwrap()).unwrap().0
    }

    /// Also from the files of ngspice 47, on a mesh from 1 to 4 um.
    #[test]
    fn a_profile_without_a_place_is_in_the_centre() {
        let profile = read("exp p.type conc=-1 char.l=0.5");
        for (x, expected) in [(1.0, 0.050), (2.5, 1.0), (3.0, 0.368)] {
            assert!((profile.at(x, [1.0, 4.0]) + expected).abs() < 1e-3, "{x}");
        }
        assert_eq!(read("unif p.type conc=1").at(4.0, [1.0, 4.0]), -1.0);
    }

    /// ngspice 47 on a mesh with steps of 0.05 um: two regions share a node, or none has it.
    #[test]
    fn rounding_decides_about_a_node_on_an_edge() {
        let count = |edge: &str, steps: u32| {
            let x = (0..steps).fold(0.0, |x, _| x + 0.05);
            let share =
                |side: &str| read(&format!("unif n.type conc=1 {side}={edge}")).at(x, [0.0, 3.0]);
            [share("x.h"), share("x.l")]
        };
        assert_eq!(count("0.7", 14), [1.0, 1.0]);
        assert_eq!(count("0.6", 12), [1.0, 0.0]);
        assert_eq!(count("1.0", 20), [0.0, 1.0]);
        assert_eq!(count("1.5", 30), [0.0, 1.0]);
    }

    /// The doping at every 0.2 um from 0 to 1.2 with a constant part from 0.4 to 0.8,
    /// as ngspice 47 writes it.
    #[test]
    fn shapes_are_those_of_ngspice() {
        let shapes: [(&str, [f64; 7]); 9] = [
            ("unif", [0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0]),
            ("linear", [0.6, 0.8, 1.0, 1.0, 1.0, 0.8, 0.6]),
            ("gauss", [0.8521, 0.9608, 1.0, 1.0, 1.0, 0.9608, 0.8521]),
            ("exp", [0.6703, 0.8187, 1.0, 1.0, 1.0, 0.8187, 0.6703]),
            ("erfc", [0.57161, 0.7773, 1.0, 1.0, 1.0, 0.7773, 0.57161]),
            ("erfc loc=0.2", [0.7773, 1.0, 0.7773, 0.7773, 0.7773, 1.0, 0.7773]),
            ("erfc char.l=0.5", [0.2579, 0.57161, 1.0, 1.0, 1.0, 0.57161, 0.2579]),
            ("gauss loc=0.2", [0.9608, 1.0, 0.9608, 0.9608, 0.9608, 1.0, 0.9608]),
            ("gauss loc=-0.2", [0.6977, 0.8521, 0.9608, 0.9608, 0.9608, 0.8521, 0.6977]),
        ];
        for (shape, expected) in shapes {
            let profile = read(&format!("{shape} p.type conc=1 x.l=0.4 x.h=0.8"));
            for (index, expected) in expected.into_iter().enumerate() {
                let value = -profile.at(0.2 * index as f64, [0.0, 2.0]);
                assert!((value - expected).abs() < 1e-4, "{shape} {index}: {value}");
            }
        }
    }

    /// ngspice 47 with the same numbers in its file, at every 0.2 um from 0 to 2.
    #[test]
    fn a_file_gives_points_between_which_the_doping_is_a_line() {
        let file = "ascii infile=\"d.dat\" file.numbers=4 0 1e18 0.4 1e17 1 1e16 1.6 1e15";
        let table = [
            ("", [1e16, 4e16, 7e16, 1e17, 5.5e17, 1e18, 5.5e17]),
            ("x.l=0.4 x.h=0.8", [1e17, 5.5e17, 1e18, 1e18, 1e18, 5.5e17, 1e17]),
            ("loc=-0.2", [7e15, 1e16, 4e16, 7e16, 1e17, 5.5e17, 1e17]),
            ("char.l=2", [8.5e16, 1e17, 3.25e17, 5.5e17, 7.75e17, 1e18, 7.75e17]),
            ("x.l=2", [1e15, 1e15, 1e15, 4e15, 7e15, 1e16, 4e16]),
        ];
        for (more, expected) in table {
            let profile = read(&format!("{file} n.type {more}"));
            for (index, expected) in expected.into_iter().enumerate() {
                let value = profile.at(0.2 * index as f64, [0.0, 2.0]);
                assert!((value / expected - 1.0).abs() < 1e-6, "{more} {index}: {value:e}");
            }
        }
    }

    #[test]
    fn a_file_must_have_its_points() {
        let error = |text: &str| {
            Profile::read(&mut Card::parse(&format!("doping {text}")).unwrap()).unwrap_err()
        };
        assert!(error("ascii p.type").contains("`infile`"));
        assert!(error("ascii infile=a").contains("was not read"));
        assert!(error("ascii infile=a file.numbers=3 0 1 1 1").contains("begins with 3"));
        assert!(error("ascii infile=a file.numbers=2 1 1 0 1").contains("must increase"));
        assert!(error("ascii suprem3 infile=a").contains("SUPREM-3"));
    }

    #[test]
    fn the_two_formulas_of_the_error_function_meet() {
        for (x, expected) in [
            (0.0, 1.0),
            (1.0, 0.157_299_207),
            (2.499_999, 4.069_542e-4),
            (2.500_001, 4.069_498e-4),
            (4.0, 1.541_726e-8),
        ] {
            assert!((erfc(x) / expected - 1.0).abs() < 1e-6, "{x}: {:e}", erfc(x));
        }
    }

    /// ngspice 47 wrote these to its files for a mesh from 0 to 1 um in both directions.
    #[test]
    fn a_profile_in_a_plane_falls_off_to_the_side_as_the_card_says() {
        let share = |text: &str, x: f64, y: f64| {
            let card = format!("doping {text} n.type conc=1");
            let (profile, idle) = Profile::read_plane(&mut Card::parse(&card).unwrap()).unwrap();
            assert!(idle.is_empty());
            profile.at_point([x, y], [[0.0, 1.0]; 2])
        };
        let corner = "x.l=0 x.h=0.4 y.l=0 y.h=0 char.l=0.3";
        for (shape, x, y, expected) in [
            // The same shape beside the profile, or the distance from the constant part.
            ("exp", 0.8, 0.4, (-0.8_f64 / 0.3).exp()),
            ("exp lat.rotate", 0.8, 0.3, (-0.5_f64 / 0.3).exp()),
            ("gauss ratio=0.5", 0.5, 0.0, (-(0.2_f64 / 0.3).powi(2)).exp()),
            ("lin", 0.5, 0.15, 0.5 * 2.0 / 3.0),
            ("exp lat.unif", 0.4, 0.6, (-2.0_f64).exp()),
            ("exp lat.unif", 0.6, 0.0, 0.0),
            ("gauss lat.exp x.axis", 0.7, 0.3, (-2.0_f64).exp()),
            ("gauss lat.gauss", 0.7, 0.3, (-2.0_f64).exp()),
        ] {
            let found = share(&format!("{shape} {corner}"), x, y);
            assert!((found - expected).abs() < 1e-9, "{shape}: {found} is not {expected}");
        }
        // Ends that are missing are those of the mesh along the axis of a uniform shape, and
        // elsewhere the constant part is a line.
        let edge = "y.l=0.2 y.h=0.4 x.l=0.6 char.l=0.1";
        assert_eq!(share(&format!("unif {edge}"), 1.0, 0.3), 1.0);
        assert_eq!(share(&format!("gauss lat.unif {edge}"), 1.0, 0.3), 1.0);
        assert!(share(&format!("unif lat.gauss {edge}"), 1.0, 0.3) < 1e-6);
    }

    #[test]
    fn a_profile_has_one_lateral_shape_and_one_axis() {
        for (text, message) in [
            ("lat.unif lat.gauss", "a doping profile has only one lateral shape"),
            ("lat.rotate lat.gauss", "a doping profile has only one lateral shape"),
            ("x.axis y.axis", "a doping profile has only one axis"),
        ] {
            let card = format!("doping gauss conc=1 {text}");
            let error = Profile::read_plane(&mut Card::parse(&card).unwrap()).unwrap_err();
            assert_eq!(error, message);
        }
    }
}
