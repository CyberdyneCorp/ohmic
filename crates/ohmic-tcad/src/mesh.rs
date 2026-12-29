//! The positions of the nodes along one axis.

use crate::card::Card;
use crate::spacing::{self, Grading};

/// The most nodes that a mesh may have.
pub(crate) const MOST_NODES: usize = 10_000;

/// Collects the `x.mesh` or the `y.mesh` cards, each of which adds a line and steps up to it.
#[derive(Debug, Default)]
pub(crate) struct MeshCards {
    /// Positions in um.
    nodes: Vec<f64>,
    /// The number that the last line has.
    last: u32,
}

impl MeshCards {
    /// Adds what a card says. Returns the parameters without effect.
    pub(crate) fn add(&mut self, card: &mut Card) -> Result<Vec<&'static str>, String> {
        let (location, width) = (card.place("location"), card.positive("width")?);
        let number = card.count("number")?;
        let grading = read_grading(card, number.is_some())?;
        let end = match (location, width) {
            (Some(_), Some(_)) => return Err("give either `location` or `width`".to_owned()),
            (None, None) => return Err("a line of the mesh needs a `location`".to_owned()),
            (Some(location), None) => location,
            (None, Some(width)) => {
                if self.nodes.is_empty() {
                    self.nodes.push(0.0);
                }
                self.nodes.last().map_or(0.0, |last| last + width)
            }
        };
        let Some(&start) = self.nodes.last() else {
            self.last = number.unwrap_or(1);
            self.nodes.push(end);
            // There are no steps before the first line.
            return Ok(card.without_effect(&["ratio", "h.start", "h.end", "h.max"]));
        };
        if let Some(grading) = grading {
            self.add_graded(start, end, grading)?;
            return Ok(if number.is_some() { vec!["number"] } else { Vec::new() });
        }
        let Some(number) = number else {
            return Err("a line of the mesh needs its `number`, or `h.start` or `h.end`".to_owned());
        };
        // With a width, the number counts the steps and not the lines.
        let steps = if width.is_some() { Some(number) } else { number.checked_sub(self.last) };
        let steps = steps.filter(|steps| *steps > 0);
        let steps = steps.ok_or("the numbers of the lines of a mesh must increase")?;
        self.check(start, end, steps as usize)?;
        let step = (end - start) / f64::from(steps);
        let mut place = start;
        for _ in 1..steps {
            place += step;
            self.nodes.push(place);
        }
        self.nodes.push(end);
        self.last = if width.is_some() { self.last + number } else { number };
        Ok(Vec::new())
    }

    fn check(&self, start: f64, end: f64, steps: usize) -> Result<(), String> {
        if end <= start {
            return Err("the locations of the lines of a mesh must increase".to_owned());
        }
        if self.nodes.len() + steps > MOST_NODES {
            return Err(format!("a mesh has at most {MOST_NODES} nodes"));
        }
        Ok(())
    }

    fn add_graded(&mut self, start: f64, end: f64, grading: Grading) -> Result<(), String> {
        self.check(start, end, 0)?;
        let steps = spacing::steps(end - start, grading)?;
        self.check(start, end, steps.len())?;
        let mut place = start;
        for step in &steps[..steps.len() - 1] {
            place += step;
            self.nodes.push(place);
        }
        self.nodes.push(end);
        self.last += steps.len() as u32;
        Ok(())
    }

    /// The positions in um. The cards have a `name`, and there must be at least so many nodes.
    pub(crate) fn finish(self, name: &str, least: usize) -> Result<Vec<f64>, String> {
        if self.nodes.len() < least {
            let least = if least == 2 { "two lines" } else { "three nodes" };
            return Err(format!("the mesh needs at least {least}; add `{name}` cards"));
        }
        Ok(self.nodes)
    }
}

/// The growth of the steps up to a line. With only a number, they are equal.
fn read_grading(card: &mut Card, has_number: bool) -> Result<Option<Grading>, String> {
    let ratio = card.positive("ratio")?;
    let ends = [card.positive("h.start")?, card.positive("h.end")?];
    let largest = card.positive("h.max")?;
    let is_graded = match ratio {
        Some(_) => true,
        // As in ngspice, a number counts more than the steps alone.
        None if has_number => {
            let written = [("h.start", ends[0]), ("h.end", ends[1]), ("h.max", largest)];
            if let Some((name, _)) = written.iter().find(|(_, value)| value.is_some()) {
                return Err(format!("`{name}` and `number` need a `ratio`, or leave out `number`"));
            }
            false
        }
        None => ends.iter().any(Option::is_some) || largest.is_some(),
    };
    Ok(is_graded.then(|| Grading { ratio: ratio.unwrap_or(1.0), ends, largest }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(cards: &[&str]) -> Result<Vec<f64>, String> {
        let mut mesh = MeshCards::default();
        for card in cards {
            mesh.add(&mut Card::parse(card).unwrap())?;
        }
        mesh.finish("x.mesh", 3)
    }

    /// The expected nodes are those that ngspice 47 writes to its files.
    #[test]
    fn numbers_count_lines_and_with_a_width_steps() {
        let nodes = mesh(&["x.mesh loc=0 num=1", "x.mesh loc=1 num=5", "x.mesh loc=2 num=7"]);
        assert_eq!(nodes.unwrap(), [0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0]);
        let nodes = mesh(&["x.mesh w=1 n=4", "x.mesh w=1 n=2"]);
        assert_eq!(nodes.unwrap(), [0.0, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0]);
        let nodes = mesh(&["x.mesh loc=0 n=0", "x.mesh loc=1 n=4"]);
        assert_eq!(nodes.unwrap(), [0.0, 0.25, 0.5, 0.75, 1.0]);
    }

    /// A graded line goes on with the numbers, and its own number has no effect.
    #[test]
    fn graded_lines_join_the_others() {
        let nodes = mesh(&["x.mesh w=1 r=1.5 h.e=0.1", "x.mesh loc=2 n=7"]).unwrap();
        assert_eq!(nodes.len(), 8);
        assert_eq!((nodes[0], nodes[5], nodes[7]), (0.0, 1.0, 2.0));
        assert!((nodes[4] - 0.9).abs() < 1e-9);
        let mut mesh = MeshCards::default();
        let mut card = Card::parse("x.mesh w=1 r=1.5 h.s=0.1 n=3").unwrap();
        assert_eq!(mesh.add(&mut card), Ok(vec!["number"]));
        let mut mesh = MeshCards::default();
        let mut card = Card::parse("x.mesh loc=0 h.s=0.1 r=1.5").unwrap();
        assert_eq!(mesh.add(&mut card), Ok(vec!["ratio", "h.start"]));
    }

    #[test]
    fn impossible_meshes_are_refused() {
        let error = |cards: &[&str]| mesh(cards).unwrap_err();
        assert!(error(&["x.mesh loc=0 n=1"]).contains("at least three"));
        assert!(error(&["x.mesh loc=0 n=3", "x.mesh loc=1 n=2"]).contains("must increase"));
        assert!(error(&["x.mesh loc=1 n=1", "x.mesh loc=0 n=9"]).contains("must increase"));
        assert!(error(&["x.mesh loc=0 n=1", "x.mesh loc=1 n=99999"]).contains("at most"));
        assert!(error(&["x.mesh loc=0 n=1", "x.mesh loc=1"]).contains("`number`"));
        assert!(error(&["x.mesh w=1 n=9 h.s=0.1"]).contains("`ratio`"));
        assert!(error(&["x.mesh w=1 r=1.2"]).contains("`h.start` or `h.end`"));
    }
}
