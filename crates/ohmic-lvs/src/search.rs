//! Looks for a way to lay one graph onto the other.

use crate::graph::Graph;
use crate::partition::{Conflict, Partition};

/// How many decisions may turn out wrong before the search gives up. Real circuits need none
/// or a few: where corners look alike after the refinement, any choice is right as a rule.
const PATIENCE: usize = 2000;

/// How sure a comparison has to be.
#[derive(Clone, Copy)]
pub(crate) struct Care {
    /// How many decisions may turn out wrong.
    pub(crate) patience: usize,
    /// How much closer than their tolerance sizes have to be, as a share.
    pub(crate) margin: f64,
}

/// What decides about flat circuits.
pub(crate) const USUAL: Care = Care { patience: PATIENCE, margin: 0.0 };
/// What decides about cells, so that flat circuits give the same answer: sizes that add up in
/// another order are rounded in another way, and a search with wrong decisions could take longer.
pub(crate) const STRICT: Care = Care { patience: 0, margin: 1e-10 };

/// How a search ended without a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The graphs differ.
    Different,
    /// Nobody knows: too many decisions were wrong.
    Undecided,
}

/// One choice between corners that look alike.
struct Decision {
    mark: usize,
    cell: usize,
    corner: usize,
    first: usize,
    /// The partners to try after `first`, once that was wrong.
    others: Option<Vec<usize>>,
}

/// Finds a partner for each corner. `best` picks the partner to try first among those of
/// the other side that look alike. After more than `patience` wrong decisions it gives up.
pub(crate) fn search(
    partition: &mut Partition<'_, '_>,
    best: &dyn Fn(usize, &[usize]) -> Option<usize>,
    patience: usize,
) -> Result<Vec<usize>, Failure> {
    partition.refine().map_err(|Conflict| Failure::Different)?;
    let mut decisions: Vec<Decision> = Vec::new();
    let mut wrong = 0;
    let mut from = 0;
    while let Some(cell) = partition.open_cell(from) {
        let members = partition.members(1, cell);
        let (Some(&corner), Some(&last)) = (partition.members(0, cell).last(), members.last())
        else {
            return Err(Failure::Undecided);
        };
        let first = best(corner, members).unwrap_or(last);
        decisions.push(Decision { mark: partition.mark(), cell, corner, first, others: None });
        from = cell;
        let mut pair = [corner, first];
        while partition.pair(pair).and_then(|()| partition.refine()) == Err(Conflict) {
            wrong += 1;
            if wrong > patience {
                return Err(Failure::Undecided);
            }
            (from, pair) = other_choice(partition, &mut decisions).ok_or(Failure::Different)?;
        }
    }
    Ok(partition.partners())
}

/// Goes back to the last decision that has another choice. Returns its cell and the pair.
fn other_choice(
    partition: &mut Partition<'_, '_>,
    decisions: &mut Vec<Decision>,
) -> Option<(usize, [usize; 2])> {
    while let Some(decision) = decisions.last_mut() {
        partition.undo(decision.mark);
        let Decision { cell, corner, first, .. } = *decision;
        let others = decision.others.get_or_insert_with(|| {
            partition.members(1, cell).iter().copied().filter(|&other| other != first).collect()
        });
        if let Some(partner) = others.pop() {
            return Some((cell, [corner, partner]));
        }
        decisions.pop();
    }
    None
}

/// Whether `partners` lays one graph exactly onto the other. It looks at every pin again and
/// uses nothing of the search, so that an error there can never become a wrong "they match".
pub(crate) fn is_proof(graphs: [&Graph<'_>; 2], partners: &[usize]) -> bool {
    let [own, other] = graphs;
    let devices = own.devices;
    let mut is_taken = vec![false; other.len()];
    if partners.len() != own.len() || own.len() != other.len() || devices != other.devices {
        return false;
    }
    for (corner, &partner) in partners.iter().enumerate() {
        let is_device = |corner: usize| corner < devices;
        if is_device(corner) != is_device(partner)
            || std::mem::replace(&mut is_taken[partner], true)
        {
            return false;
        }
    }
    let circuits = [own.circuit, other.circuit];
    (0..devices).all(|at| {
        let [device, partner] = [&circuits[0].devices[at], &circuits[1].devices[partners[at]]];
        let class = &circuits[0].classes[device.class];
        let place = |net: usize| own.corners[net].map(|corner| partners[corner]);
        let fits = |pin: usize, to: usize| {
            place(device.nets[pin]).is_some()
                && place(device.nets[pin]) == other.corners[partner.nets[to]]
        };
        let straight = |pin: usize| fits(pin, pin);
        // Every pin of a group needs one of its own there.
        let exchanged = |group: &Vec<usize>| {
            let mut left = group.clone();
            group.iter().all(|&pin| {
                let found = left.iter().position(|&to| fits(pin, to));
                found.map(|at| left.swap_remove(at)).is_some()
            })
        };
        let is_alone = |pin: &usize| !class.groups.iter().any(|group| group.contains(pin));
        device.class == partner.class
            && device.nets.len() == class.pins
            && partner.nets.len() == class.pins
            && ((0..class.pins).all(straight)
                || (0..class.pins).filter(is_alone).all(straight)
                    && class.groups.iter().all(exchanged))
    })
}
