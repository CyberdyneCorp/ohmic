//! A number that tells whether the elements of two circuits are the same.

use std::collections::HashSet;
use std::fmt::{self, Write};
use std::sync::Arc;

use ohmic_device::{ElementSpec, ModelCard};

/// The hash FNV-1a, which is the same in every process.
struct Hash(u64);

impl Write for Hash {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        Ok(())
    }
}

/// What the elements and their models add up to, with every value that the netlist gives.
pub(crate) fn of(specs: &[ElementSpec]) -> u64 {
    let mut hash = Hash(0xcbf2_9ce4_8422_2325);
    // Elements share cards, which are long.
    let mut known: HashSet<*const ModelCard> = HashSet::new();
    for ElementSpec { name, kind, terminals, model, params } in specs {
        // A hash accepts every text.
        let _ = write!(hash, "{name}{kind:?}{terminals:?}{params:?}");
        if let Some(card) = model {
            let _ = write!(hash, "{}", card.name);
            if known.insert(Arc::as_ptr(card)) {
                let _ = write!(hash, "{card:?}");
            }
        }
    }
    hash.0
}
