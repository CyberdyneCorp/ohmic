//! Where the pins of a turned or mirrored symbol are.

use crate::sheet::Point;

/// The place of a symbol and the matrix of its turn. In a library y points up, on a sheet down.
pub(crate) struct Placing {
    at: Point,
    /// The x and the y of the sheet, each from the x and the y of the library.
    x: [i64; 2],
    y: [i64; 2],
}

impl Placing {
    /// `None` if the angle is none of a quarter turn, or the mirror none of `x` and `y`.
    pub(crate) fn new(at: Point, angle: &str, mirror: Option<&str>) -> Option<Self> {
        let (mut x, mut y) = match angle.parse::<f64>().ok()? {
            0.0 => ([1, 0], [0, -1]),
            90.0 => ([0, -1], [-1, 0]),
            180.0 => ([-1, 0], [0, 1]),
            270.0 => ([0, 1], [1, 0]),
            _ => return None,
        };
        // Mirrored after the turn, at the line that the letter names.
        match mirror {
            None => {}
            Some("x") => y = y.map(|factor: i64| -factor),
            Some("y") => x = x.map(|factor: i64| -factor),
            Some(_) => return None,
        }
        Some(Self { at, x, y })
    }

    pub(crate) fn apply(&self, pin: Point) -> Point {
        let along = |row: [i64; 2]| row[0] * pin.x + row[1] * pin.y;
        Point { x: self.at.x + along(self.x), y: self.at.y + along(self.y) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where KiCad 9 finds two pins at every turn: `(1, 2)` and `(-1, 0)` in the library.
    #[test]
    fn turns_and_mirrors_are_those_of_kicad() {
        for (angle, mirror, first, second) in [
            ("0", None, (1, -2), (-1, 0)),
            ("0", Some("x"), (1, 2), (-1, 0)),
            ("0", Some("y"), (-1, -2), (1, 0)),
            ("90", None, (-2, -1), (0, 1)),
            ("90", Some("x"), (-2, 1), (0, -1)),
            ("90", Some("y"), (2, -1), (0, 1)),
            ("180", None, (-1, 2), (1, 0)),
            ("180", Some("x"), (-1, -2), (1, 0)),
            ("180", Some("y"), (1, 2), (-1, 0)),
            ("270", None, (2, 1), (0, -1)),
            ("270", Some("x"), (2, -1), (0, 1)),
            ("270", Some("y"), (-2, 1), (0, -1)),
        ] {
            let at = Point { x: 100, y: 200 };
            let placing = Placing::new(at, angle, mirror).unwrap();
            let expected = |(x, y): (i64, i64)| Point { x: 100 + x, y: 200 + y };
            assert_eq!(placing.apply(Point { x: 1, y: 2 }), expected(first), "{angle} {mirror:?}");
            assert_eq!(
                placing.apply(Point { x: -1, y: 0 }),
                expected(second),
                "{angle} {mirror:?}"
            );
        }
        assert!(Placing::new(Point::default(), "45", None).is_none());
        assert!(Placing::new(Point::default(), "0", Some("z")).is_none());
    }
}
