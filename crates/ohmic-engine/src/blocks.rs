//! The parts of `G + s C` that can be solved one after the other.
//!
//! With its rows and columns in a suitable order, the matrix is zero below a
//! diagonal of square blocks, and its determinant is the product of theirs.
//! The blocks follow from which entries are zero, so taking the matrix apart
//! costs no digits. Solved as a whole, a chain of stages of very different
//! gain and speed would lose many.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};

use crate::pencil::{AlwaysSingular, Pencil};

/// Row, column, conductance and capacitance.
pub(crate) type Entry = (usize, usize, f64, f64);

/// The finite `s` at which `G + s C` is singular, from the smallest to the
/// largest. Entries at the same place are added.
pub(crate) fn roots(
    size: usize,
    entries: &[Entry],
    cancel: &CancelToken,
) -> SimResult<Result<Vec<Complex64>, AlwaysSingular>> {
    let entries = summed(entries);
    let Some(blocks) = Blocks::new(size, &entries, cancel)? else {
        return Ok(Err(AlwaysSingular));
    };
    let mut roots = Vec::new();
    for (size, entries) in blocks.split(&entries) {
        match Pencil::new(size, &entries).roots(cancel)? {
            Ok(found) => roots.extend(found),
            Err(singular) => return Ok(Err(singular)),
        }
    }
    // Conjugate pairs have one size, so they stay side by side.
    roots.sort_by(|a, b| a.norm().total_cmp(&b.norm()));
    Ok(Ok(roots))
}

/// One entry for each place that is not zero.
fn summed(entries: &[Entry]) -> Vec<Entry> {
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|&(row, column, ..)| (row, column));
    let mut summed: Vec<Entry> = Vec::with_capacity(sorted.len());
    for entry in sorted {
        match summed.last_mut() {
            Some(last) if (last.0, last.1) == (entry.0, entry.1) => {
                last.2 += entry.2;
                last.3 += entry.3;
            }
            _ => summed.push(entry),
        }
    }
    summed.retain(|&(_, _, g, c)| g != 0.0 || c != 0.0);
    summed
}

/// The block of each row and column, and the place in it.
struct Blocks {
    rows: Vec<(usize, usize)>,
    columns: Vec<(usize, usize)>,
    sizes: Vec<usize>,
}

impl Blocks {
    /// `None` when no order of the rows gives a diagonal without zeros. The
    /// determinant is then zero for every `s`.
    fn new(size: usize, entries: &[Entry], cancel: &CancelToken) -> SimResult<Option<Self>> {
        let mut columns_of = vec![Vec::new(); size];
        for &(row, column, ..) in entries {
            columns_of[row].push(column);
        }
        let Some(row_of) = diagonal(&columns_of, cancel)? else { return Ok(None) };
        // Row `a` needs row `b` when it has an entry in the column of `b`.
        let mut needs = vec![Vec::new(); size];
        let mut needed_by = vec![Vec::new(); size];
        for &(row, column, ..) in entries {
            needs[row].push(row_of[column]);
            needed_by[row_of[column]].push(row);
        }
        let mut places: Vec<Option<(usize, usize)>> = vec![None; size];
        let mut sizes = Vec::new();
        for first in 0..size {
            if places[first].is_some() {
                continue;
            }
            cancel.check()?;
            // Rows that need each other belong to one block.
            let (ahead, behind) = (reached(first, &needs), reached(first, &needed_by));
            let members = (0..size).filter(|&row| ahead[row] && behind[row]);
            let mut count = 0;
            for row in members {
                places[row] = Some((sizes.len(), count));
                count += 1;
            }
            sizes.push(count);
        }
        let rows: Vec<(usize, usize)> = places.into_iter().flatten().collect();
        let columns = row_of.iter().map(|&row| rows[row]).collect();
        Ok(Some(Self { rows, columns, sizes }))
    }

    /// The size and the entries of every block on the diagonal.
    fn split(&self, entries: &[Entry]) -> Vec<(usize, Vec<Entry>)> {
        let mut parts: Vec<_> = self.sizes.iter().map(|&size| (size, Vec::new())).collect();
        for &(row, column, g, c) in entries {
            let ((block, row), (other, column)) = (self.rows[row], self.columns[column]);
            if block == other {
                parts[block].1.push((row, column, g, c));
            }
        }
        parts
    }
}

/// Gives every column a row of its own with an entry there.
fn diagonal(columns_of: &[Vec<usize>], cancel: &CancelToken) -> SimResult<Option<Vec<usize>>> {
    let mut row_of: Vec<Option<usize>> = vec![None; columns_of.len()];
    for first in 0..columns_of.len() {
        cancel.check()?;
        // Looks for a free column. A row that has to give up its column on the
        // way gets the one that was found from it.
        let mut found_from: Vec<Option<usize>> = vec![None; columns_of.len()];
        let mut waiting = vec![first];
        let mut free = None;
        while let (None, Some(row)) = (free, waiting.pop()) {
            for &column in &columns_of[row] {
                if found_from[column].is_some() {
                    continue;
                }
                found_from[column] = Some(row);
                match row_of[column] {
                    Some(owner) => waiting.push(owner),
                    None => free = Some(column),
                }
            }
        }
        if free.is_none() {
            return Ok(None);
        }
        while let Some((column, row)) = free.and_then(|column| Some((column, found_from[column]?)))
        {
            let given_up = (0..row_of.len()).find(|&other| row_of[other] == Some(row));
            row_of[column] = Some(row);
            free = given_up;
        }
    }
    Ok(row_of.into_iter().collect())
}

/// Which rows can be reached from `first`, itself included.
fn reached(first: usize, next: &[Vec<usize>]) -> Vec<bool> {
    let mut reached = vec![false; next.len()];
    reached[first] = true;
    let mut waiting = vec![first];
    while let Some(row) = waiting.pop() {
        for &other in &next[row] {
            if !reached[other] {
                reached[other] = true;
                waiting.push(other);
            }
        }
    }
    reached
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(size: usize, entries: &[Entry]) -> Result<Vec<Complex64>, AlwaysSingular> {
        roots(size, entries, &CancelToken::default()).unwrap()
    }

    #[test]
    fn a_triangular_matrix_gives_the_roots_of_its_diagonal() {
        // The rows stand in another order than the columns, and the coupling
        // is far larger than the diagonal.
        let entries = [
            (0, 1, 2.0, 1.0),
            (0, 2, 1e200, 0.0),
            (1, 2, 3.0, 1.0),
            (1, 0, 1e200, 0.0),
            (2, 0, 4.0, 1.0),
        ];
        let expected = [-2.0, -3.0, -4.0].map(Complex64::from);
        assert_eq!(find(3, &entries), Ok(expected.to_vec()));
    }

    #[test]
    fn rows_that_need_each_other_stay_together() {
        // An oscillator at 2 and a pole at -5 that it drives.
        let entries = [
            (0, 0, 0.0, 1.0),
            (0, 1, -1.0, 0.0),
            (1, 0, 4.0, 0.0),
            (1, 1, 0.0, 1.0),
            (2, 1, 7.0, 0.0),
            (2, 2, 5.0, 1.0),
        ];
        let found = find(3, &entries).unwrap();
        let expected = [Complex64::new(0.0, 2.0), Complex64::new(0.0, -2.0), (-5.0).into()];
        assert_eq!(found.len(), 3);
        for (found, expected) in found.iter().zip(expected) {
            assert!((found - expected).norm() < 1e-14, "{found} is not {expected}");
        }
    }

    #[test]
    fn a_matrix_without_a_diagonal_is_singular() {
        // Two rows with one column between them, and entries that cancel.
        assert_eq!(find(2, &[(0, 0, 1.0, 1.0), (1, 0, 2.0, 1.0)]), Err(AlwaysSingular));
        assert_eq!(find(1, &[(0, 0, 1.0, 1.0), (0, 0, -1.0, -1.0)]), Err(AlwaysSingular));
        assert_eq!(find(0, &[]), Ok(Vec::new()));
    }
}
