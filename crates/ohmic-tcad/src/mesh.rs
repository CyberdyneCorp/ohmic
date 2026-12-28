//! The positions of the nodes along one axis.

use crate::card::Card;

/// The most nodes that a mesh may have.
const MOST_NODES: usize = 10_000;

/// Collects the `x.mesh` cards, each of which adds a line and equal steps up to it.
#[derive(Debug, Default)]
pub(crate) struct MeshCards {
    /// Positions in um.
    nodes: Vec<f64>,
    /// The number that the last line has.
    last: u32,
}

impl MeshCards {
    pub(crate) fn add(&mut self, card: &mut Card) -> Result<(), String> {
        let (location, width) = (card.number("location"), card.positive("width")?);
        let number = card.count("number")?;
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
            return Ok(());
        };
        let Some(number) = number else {
            return Err("a line of the mesh needs its `number`".to_owned());
        };
        // With a width, the number counts the steps and not the lines.
        let steps = if width.is_some() { Some(number) } else { number.checked_sub(self.last) };
        let steps = steps.filter(|steps| *steps > 0);
        let steps = steps.ok_or("the numbers of the lines of a mesh must increase")?;
        if end <= start {
            return Err("the locations of the lines of a mesh must increase".to_owned());
        }
        if self.nodes.len() + steps as usize > MOST_NODES {
            return Err(format!("a mesh has at most {MOST_NODES} nodes"));
        }
        let step = (end - start) / f64::from(steps);
        self.nodes.extend((1..steps).map(|index| start + step * f64::from(index)));
        self.nodes.push(end);
        self.last = if width.is_some() { self.last + number } else { number };
        Ok(())
    }

    /// The positions in um.
    pub(crate) fn finish(self) -> Result<Vec<f64>, String> {
        if self.nodes.len() < 3 {
            return Err("the mesh needs at least three nodes; add `x.mesh` cards".to_owned());
        }
        Ok(self.nodes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(cards: &[&str]) -> Result<Vec<f64>, String> {
        let mut mesh = MeshCards::default();
        for card in cards {
            mesh.add(&mut Card::parse(card).unwrap())?;
        }
        mesh.finish()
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

    #[test]
    fn impossible_meshes_are_refused() {
        let error = |cards: &[&str]| mesh(cards).unwrap_err();
        assert!(error(&["x.mesh loc=0 n=1"]).contains("at least three"));
        assert!(error(&["x.mesh loc=0 n=3", "x.mesh loc=1 n=2"]).contains("must increase"));
        assert!(error(&["x.mesh loc=1 n=1", "x.mesh loc=0 n=9"]).contains("must increase"));
        assert!(error(&["x.mesh loc=0 n=1", "x.mesh loc=1 n=99999"]).contains("at most"));
        assert!(error(&["x.mesh loc=0 n=1", "x.mesh loc=1"]).contains("`number`"));
    }
}
