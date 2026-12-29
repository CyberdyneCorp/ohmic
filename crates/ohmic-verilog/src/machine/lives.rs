//! The variables that several processes have at the same time, each for itself.
//!
//! A variable has one place in the store. The variables of a block with a `fork` that nobody waits
//! for, and those of the parts of such a `fork`, are needed several times. They form a frame, and
//! each start of the block begins a life of it. The store has the values of one life of each frame,
//! and the others are here. Before a process goes on, the values of its own lives come to the store.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::State;
use crate::bits::Bits;
use crate::design::{Design, SignalId};

#[derive(Clone, Debug, Default)]
pub(super) struct Lives {
    /// The life of each frame whose values are in the store.
    present: BTreeMap<u32, u32>,
    all: BTreeMap<u32, Life>,
    /// The last number that a life got.
    given: u32,
}

#[derive(Clone, Debug, Default)]
struct Life {
    /// How many processes see it.
    count: u32,
    frame: u32,
    /// The values while another life of the frame is in the store.
    values: Vec<Bits>,
}

impl Lives {
    /// The values that are not in the store, with their signals.
    pub(super) fn kept<'d>(
        &'d self,
        design: &'d Design,
    ) -> impl Iterator<Item = (SignalId, &'d Bits)> {
        self.all
            .values()
            .flat_map(|life| design.frames[life.frame as usize].iter().copied().zip(&life.values))
    }
}

impl State {
    /// Begins a life of a frame for a process, which does not see the one from before any more.
    pub(super) fn begin_life(&mut self, design: &Design, index: u32, frame: u32) {
        self.set_aside(design, frame);
        let lives = Arc::make_mut(&mut self.lives);
        lives.given += 1;
        let number = lives.given;
        lives.all.insert(number, Life { count: 1, frame, values: Vec::new() });
        lives.present.insert(frame, number);
        for signal in &design.frames[frame as usize] {
            self.work += 1;
            self.store.clear(design.signal(*signal));
        }
        let own = &mut self.bonds[index as usize].lives;
        match own.iter_mut().find(|(known, _)| *known == frame) {
            Some(known) => {
                let old = std::mem::replace(known, (frame, number));
                self.end_life(old);
            }
            None => own.push((frame, number)),
        }
    }

    /// Takes the values of a frame out of the store.
    fn set_aside(&mut self, design: &Design, frame: u32) {
        let lives = Arc::make_mut(&mut self.lives);
        let Some(present) = lives.present.get(&frame) else { return };
        let Some(life) = lives.all.get_mut(present) else { return };
        let signals = &design.frames[frame as usize];
        self.work += signals.len() as u64;
        life.values =
            signals.iter().map(|signal| self.store.whole(design.signal(*signal))).collect();
    }

    /// Puts the values that a process sees into the store.
    #[inline(never)]
    pub(super) fn load_lives(&mut self, design: &Design, index: u32) {
        for at in 0..self.bonds[index as usize].lives.len() {
            let (frame, number) = self.bonds[index as usize].lives[at];
            if self.lives.present.get(&frame) == Some(&number) {
                continue;
            }
            self.set_aside(design, frame);
            let lives = Arc::make_mut(&mut self.lives);
            lives.present.insert(frame, number);
            let Some(life) = lives.all.get_mut(&number) else { continue };
            let signals = &design.frames[frame as usize];
            self.work += signals.len() as u64;
            for (signal, bits) in signals.iter().zip(std::mem::take(&mut life.values)) {
                // Nobody has set the variable, so nobody hears of it.
                self.store.write(design.signal(*signal), 0, &bits);
            }
        }
    }

    /// One more process sees these lives.
    pub(super) fn share_lives(&mut self, seen: &[(u32, u32)]) {
        for (_, number) in seen {
            if let Some(life) = Arc::make_mut(&mut self.lives).all.get_mut(number) {
                life.count += 1;
            }
        }
    }

    /// One process less sees a life.
    pub(super) fn end_life(&mut self, (frame, number): (u32, u32)) {
        let lives = Arc::make_mut(&mut self.lives);
        let Some(life) = lives.all.get_mut(&number) else { return };
        life.count -= 1;
        if life.count == 0 {
            lives.all.remove(&number);
            if lives.present.get(&frame) == Some(&number) {
                lives.present.remove(&frame);
            }
        }
    }
}
