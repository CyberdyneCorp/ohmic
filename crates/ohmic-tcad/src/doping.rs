//! Doping profiles.

use crate::card::Card;

/// How a profile falls off outside its constant part.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fall {
    Uniform,
    Linear,
    Gaussian,
    Exponential,
}

/// One `doping` card. Lengths are in um and concentrations in 1/cm3.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Profile {
    fall: Fall,
    /// Positive for donors.
    peak: f64,
    /// Where it is constant. Missing ends of a uniform profile are those of the mesh.
    low: Option<f64>,
    high: Option<f64>,
    /// How far outside the constant part the peak is.
    location: f64,
    length: f64,
    /// The domains it is for, if not all.
    pub(crate) domains: Option<Vec<f64>>,
}

impl Profile {
    pub(crate) fn read(card: &mut Card) -> Result<Self, String> {
        let falls = [
            ("uniform", Fall::Uniform),
            ("linear", Fall::Linear),
            ("gaussian", Fall::Gaussian),
            ("exponential", Fall::Exponential),
        ];
        let mut chosen = falls.into_iter().filter(|(name, _)| card.flag(name) == Some(true));
        let fall = chosen.next().map(|(_, fall)| fall);
        if chosen.next().is_some() {
            return Err("a doping profile has only one shape".to_owned());
        }
        let fall = fall.ok_or(
            "a doping profile needs a shape that is supported: `uniform`, `linear`, `gaussian` \
             or `exponential`",
        )?;
        let is_acceptor = card.flag("p.type") == Some(true);
        if card.flag("n.type") == Some(true) && is_acceptor {
            return Err("a doping profile is either `n.type` or `p.type`".to_owned());
        }
        card.flag("x.axis");
        // The type gives the sign, whatever sign is written.
        let peak = card.number("concentration").ok_or("a doping profile needs `concentration`")?;
        let peak = peak.abs();
        let [low, high] = ["x.low", "x.high"].map(|name| card.number(name));
        if let (Some(low), Some(high)) = (low, high)
            && low > high
        {
            return Err(format!("`x.low` = {low} is above `x.high` = {high}"));
        }
        Ok(Self {
            fall,
            peak: if is_acceptor { -peak } else { peak },
            low,
            high,
            location: card.number("location").unwrap_or(0.0),
            length: card.positive("char.length")?.unwrap_or(1.0),
            domains: card.list("domains"),
        })
    }

    /// The concentration at `x`, negative for acceptors, on a mesh from `start` to `end`.
    pub(crate) fn at(&self, x: f64, [start, end]: [f64; 2]) -> f64 {
        let (low, high) = if self.fall == Fall::Uniform {
            (self.low.unwrap_or(start), self.high.unwrap_or(end))
        } else {
            // Without one end, the constant part is a point, and without both the centre.
            let low = self.low.or(self.high).unwrap_or((start + end) / 2.0);
            (low, self.high.unwrap_or(low))
        };
        let outside = (low - x).max(x - high).max(0.0);
        let distance = (outside - self.location) / self.length;
        let share = match self.fall {
            Fall::Uniform => f64::from(u8::from(outside <= self.location.max(0.0) + ROUNDING)),
            Fall::Linear => (1.0 - distance.abs()).max(0.0),
            Fall::Gaussian => (-distance * distance).exp(),
            Fall::Exponential => (-distance.abs()).exp(),
        };
        self.peak * share
    }
}

/// How far a node may be off the edge of a uniform region, in um.
const ROUNDING: f64 = 1e-9;

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Profile {
        Profile::read(&mut Card::parse(&format!("doping {text}")).unwrap()).unwrap()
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

    /// The doping at every 0.2 um from 0 to 1.2 with a constant part from 0.4 to 0.8,
    /// as ngspice 47 writes it.
    #[test]
    fn shapes_are_those_of_ngspice() {
        let shapes: [(&str, [f64; 7]); 6] = [
            ("unif", [0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0]),
            ("linear", [0.6, 0.8, 1.0, 1.0, 1.0, 0.8, 0.6]),
            ("gauss", [0.8521, 0.9608, 1.0, 1.0, 1.0, 0.9608, 0.8521]),
            ("exp", [0.6703, 0.8187, 1.0, 1.0, 1.0, 0.8187, 0.6703]),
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
}
