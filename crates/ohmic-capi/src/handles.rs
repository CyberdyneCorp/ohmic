//! The handles that programs hold. Each is a number that this table knows, and nothing reads memory at it.

use std::collections::{BTreeMap, HashMap};
use std::ptr::without_provenance_mut;
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use ohmic_base::CancelToken;

use crate::circuit::Circuit;
use crate::document::Document;
use crate::failure::{Failure, Outcome, Status};
use crate::live::Live;
use crate::messages::Messages;
use crate::records::{
    OhmicComparisonData, OhmicExtractionData, OhmicFaultReportData, OhmicRankingData,
    OhmicVerificationData,
};
use crate::results::{AnalysisPart, Results, TablePart};
use crate::specification::Specified;

/// The distance between two handles, so that they look like the addresses of something.
const STEP: usize = 16;

static KNOWN: RwLock<Known> = RwLock::new(Known { last: 0, entries: BTreeMap::new() });

struct Known {
    /// The newest handle. None is used twice.
    last: usize,
    entries: BTreeMap<usize, Entry>,
}

fn known() -> RwLockReadGuard<'static, Known> {
    KNOWN.read().unwrap_or_else(PoisonError::into_inner)
}

fn known_to_change() -> RwLockWriteGuard<'static, Known> {
    KNOWN.write().unwrap_or_else(PoisonError::into_inner)
}

struct Entry {
    object: Object,
    /// Whether it belongs to results and ends with them.
    is_part: bool,
}

/// What a handle can stand for.
pub(crate) enum Object {
    Stop(CancelToken),
    Messages(Arc<Messages>),
    Circuit(Arc<Circuit>),
    Results(Arc<Results>),
    Analysis(AnalysisPart),
    Table(TablePart),
    Live(Arc<Live>),
    Specification(Arc<Specified>),
    Verification(Arc<Document<OhmicVerificationData>>),
    Ranking(Arc<Document<OhmicRankingData>>),
    Faults(Arc<Document<OhmicFaultReportData>>),
    Comparison(Arc<Document<OhmicComparisonData>>),
    Extraction(Arc<Document<OhmicExtractionData>>),
}

impl Object {
    /// The parts that end with this.
    fn parts(&self) -> Option<&Parts> {
        Some(match self {
            Self::Results(results) => &results.parts,
            Self::Verification(found) => &found.parts,
            Self::Ranking(found) => &found.parts,
            Self::Faults(found) => &found.parts,
            Self::Comparison(found) => &found.parts,
            Self::Extraction(found) => &found.parts,
            _ => return None,
        })
    }
}

/// A type that C only has pointers to.
pub(crate) trait Opaque: Sized {
    /// What a call works with. It stays even if another thread frees the handle meanwhile.
    type Held;
    const NAME: &'static str;
    fn wrap(held: Self::Held) -> Object;
    fn unwrap(object: &Object) -> Option<Self::Held>;
}

macro_rules! opaque {
    ($($(#[$text:meta])* $type:ident is $kind:ident($held:ty), $name:literal;)*) => {
        $(
            $(#[$text])*
            #[repr(C)]
            #[derive(Debug)]
            pub struct $type([u8; 0]);

            impl Opaque for $type {
                type Held = $held;
                const NAME: &'static str = $name;

                fn wrap(held: $held) -> Object {
                    Object::$kind(held)
                }

                fn unwrap(object: &Object) -> Option<$held> {
                    match object {
                        Object::$kind(held) => Some(held.clone()),
                        _ => None,
                    }
                }
            }
        )*

        impl Object {
            const fn name(&self) -> &'static str {
                match self {
                    $(Self::$kind(_) => $type::NAME,)*
                }
            }
        }
    };
}

opaque! {
    /// `ohmic_stop`: asks a calculation to end.
    OhmicStop is Stop(CancelToken), "stop handle";
    /// `ohmic_messages`: errors and warnings.
    OhmicMessages is Messages(Arc<Messages>), "list of messages";
    /// `ohmic_circuit`: a circuit that was read from a netlist.
    OhmicCircuit is Circuit(Arc<Circuit>), "circuit";
    /// `ohmic_results`: what runs gave.
    OhmicResults is Results(Arc<Results>), "set of results";
    /// `ohmic_analysis`: one analysis, a part of results.
    OhmicAnalysis is Analysis(AnalysisPart), "analysis";
    /// `ohmic_table`: one table, a part of results.
    OhmicTable is Table(TablePart), "table";
    /// `ohmic_live`: a transient analysis that waits for the program.
    OhmicLive is Live(Arc<Live>), "live analysis";
    /// `ohmic_specification`: limits, conditions and the circuit that they are for.
    OhmicSpecification is Specification(Arc<Specified>), "specification";
    /// `ohmic_verification`: whether a circuit keeps its limits.
    OhmicVerification is Verification(Arc<Document<OhmicVerificationData>>), "verification";
    /// `ohmic_ranking`: which part matters how much.
    OhmicRanking is Ranking(Arc<Document<OhmicRankingData>>), "ranking";
    /// `ohmic_fault_report`: what faults of parts do.
    OhmicFaultReport is Faults(Arc<Document<OhmicFaultReportData>>), "fault report";
    /// `ohmic_comparison`: how a layout differs from its schematic.
    OhmicComparison is Comparison(Arc<Document<OhmicComparisonData>>), "comparison";
    /// `ohmic_extraction`: the circuit of a layout.
    OhmicExtraction is Extraction(Arc<Document<OhmicExtractionData>>), "extraction";
}

/// A new handle, which the caller frees.
pub(crate) fn give<T: Opaque>(held: T::Held) -> Outcome<*mut T> {
    add::<T>(held, false).map(without_provenance_mut)
}

fn add<T: Opaque>(held: T::Held, is_part: bool) -> Outcome<usize> {
    let mut known = known_to_change();
    let number = known.last.checked_add(STEP);
    let number =
        number.ok_or_else(|| Failure::new(Status::Internal, "there are no handles left"))?;
    known.last = number;
    known.entries.insert(number, Entry { object: T::wrap(held), is_part });
    Ok(number)
}

/// What a handle stands for.
pub(crate) fn find<T: Opaque>(handle: *const T) -> Outcome<T::Held> {
    if handle.is_null() {
        return Err(Failure::argument(format!("the {} is null", T::NAME)));
    }
    let known = known();
    let entry = known.entries.get(&handle.addr()).ok_or_else(unknown::<T>)?;
    T::unwrap(&entry.object).ok_or_else(|| other_kind::<T>(&entry.object))
}

fn unknown<T: Opaque>() -> Failure {
    Failure::argument(format!("the {} was freed, or never was one", T::NAME))
}

fn other_kind<T: Opaque>(object: &Object) -> Failure {
    Failure::argument(format!(
        "expected a handle of the kind `{}`, but this one is of the kind `{}`",
        T::NAME,
        object.name()
    ))
}

/// Forgets a handle and its parts. Null is fine.
pub(crate) fn free<T: Opaque>(handle: *mut T) -> Outcome<()> {
    if handle.is_null() {
        return Ok(());
    }
    let mut known = known_to_change();
    let entry = known.entries.get(&handle.addr()).ok_or_else(unknown::<T>)?;
    if T::unwrap(&entry.object).is_none() {
        return Err(other_kind::<T>(&entry.object));
    }
    if entry.is_part {
        let message = format!("this {} belongs to results and is freed with them", T::NAME);
        return Err(Failure::argument(message));
    }
    let entry = known.entries.remove(&handle.addr());
    // Large results take their time, and others need the table. Whoever asks for a part locks the
    // parts first and the table second, so the table must be free here.
    drop(known);
    if let Some(parts) = entry.as_ref().and_then(|entry| entry.object.parts()) {
        let parts = parts.close();
        let mut known = known_to_change();
        // None of them is the last owner of the results.
        parts.iter().for_each(|part| drop(known.entries.remove(part)));
    }
    Ok(())
}

/// Names a part of some results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Messages,
    /// The numbers of the point and the analysis.
    Analysis(usize, usize),
    /// The same, and the number of the table.
    Table(usize, usize, usize),
}

/// The handles of the parts that a program has asked for. There are none once the results are freed.
pub(crate) struct Parts(Mutex<Option<HashMap<Part, usize>>>);

impl Default for Parts {
    fn default() -> Self {
        Self(Mutex::new(Some(HashMap::new())))
    }
}

impl Parts {
    /// The handle of a part, which is always the same.
    pub(crate) fn give<T: Opaque>(&self, part: Part, held: T::Held) -> Outcome<*const T> {
        let mut parts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Another thread freed the results during this call.
        let Some(parts) = &mut *parts else { return Err(unknown::<T>()) };
        let number = match parts.get(&part) {
            Some(number) => *number,
            None => {
                let number = add::<T>(held, true)?;
                parts.insert(part, number);
                number
            }
        };
        Ok(without_provenance_mut::<T>(number).cast_const())
    }

    fn close(&self) -> Vec<usize> {
        let parts = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        parts.into_iter().flat_map(HashMap::into_values).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message<T>(outcome: Outcome<T>) -> String {
        outcome.err().map(|failure| failure.message).unwrap_or_default()
    }

    #[test]
    fn a_handle_is_known_until_it_is_freed() {
        let handle = give::<OhmicStop>(CancelToken::default()).unwrap();
        assert!(find(handle.cast_const()).is_ok());
        let wrong = handle.cast::<OhmicCircuit>();
        let expected =
            "expected a handle of the kind `circuit`, but this one is of the kind `stop handle`";
        assert_eq!(message(find(wrong.cast_const())), expected);
        assert_eq!(message(free(wrong)), expected);
        assert_eq!(free(handle), Ok(()));
        let expected = "the stop handle was freed, or never was one";
        assert_eq!(message(find(handle.cast_const())), expected);
        assert_eq!(message(free(handle)), expected);
        assert_ne!(give::<OhmicStop>(CancelToken::default()).unwrap(), handle);
    }

    #[test]
    fn null_is_no_handle_but_can_be_freed() {
        assert_eq!(message(find::<OhmicStop>(std::ptr::null())), "the stop handle is null");
        assert_eq!(free::<OhmicStop>(std::ptr::null_mut()), Ok(()));
    }
}
