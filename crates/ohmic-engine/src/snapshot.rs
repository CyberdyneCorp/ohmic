//! A transient analysis in a file, to go on with it in another process.
//!
//! The file holds 64-bit words, the lowest byte first: a mark with the version of the format, what
//! tells whether the circuit is the same, everything that the next time step depends on, and a sum
//! that shows damage. The circuit itself is not in it. Its size decides how much is read; where a
//! file says a number itself, there is a limit.

use std::fmt::Write as _;
use std::io::{Read, Write};

use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, UnknownKind};

use crate::evaluate::{Conditions, Evaluation, Solution};

/// The first word. Its last digits are the version of the format.
const MARK: u64 = u64::from_le_bytes(*b"OHMSNP04");

/// Times at which the sources are compared.
const SAMPLES: u32 = 16;

/// Writes the words of a snapshot, or reads them into the same places.
pub(crate) struct Tape<'a> {
    file: File<'a>,
    sum: Sum,
}

pub(crate) enum File<'a> {
    Write(&'a mut dyn Write),
    Read(&'a mut dyn Read),
}

impl<'a> Tape<'a> {
    pub(crate) fn new(file: File<'a>) -> Self {
        Self { file, sum: Sum::default() }
    }

    /// Whether it reads.
    pub(crate) const fn reads(&self) -> bool {
        matches!(self.file, File::Read(_))
    }

    /// A word without any check.
    fn raw(&mut self, word: &mut u64) -> SimResult<()> {
        let mut bytes = word.to_le_bytes();
        let done = match &mut self.file {
            File::Write(file) => file.write_all(&bytes),
            File::Read(file) => file.read_exact(&mut bytes),
        };
        done.map_err(|error| match (&self.file, error.kind()) {
            (File::Read(_), std::io::ErrorKind::UnexpectedEof) => damaged("it ends too early"),
            _ => SimError::Request(format!("the snapshot: {error}")),
        })?;
        *word = u64::from_le_bytes(bytes);
        self.sum.add(*word);
        Ok(())
    }

    /// A whole number of at most `most`.
    pub(crate) fn count(&mut self, value: &mut u64, most: u64) -> SimResult<()> {
        self.raw(value)?;
        if *value > most { Err(damaged("a number is too large")) } else { Ok(()) }
    }

    pub(crate) fn flag(&mut self, value: &mut bool) -> SimResult<()> {
        let mut word = u64::from(*value);
        self.count(&mut word, 1)?;
        *value = word == 1;
        Ok(())
    }

    /// A number, which may be infinite.
    pub(crate) fn number(&mut self, value: &mut f64) -> SimResult<()> {
        let mut word = value.to_bits();
        self.raw(&mut word)?;
        *value = f64::from_bits(word);
        if value.is_nan() { Err(damaged("a value is not a number")) } else { Ok(()) }
    }

    /// Finite numbers, as many as there are in `values`.
    pub(crate) fn numbers(&mut self, values: &mut [f64]) -> SimResult<()> {
        for value in values {
            self.number(value)?;
            if value.is_infinite() {
                return Err(damaged("a value is infinite"));
            }
        }
        Ok(())
    }

    /// A list that is either empty or has `length` numbers.
    pub(crate) fn list(&mut self, values: &mut Vec<f64>, length: usize) -> SimResult<()> {
        let mut is_there = !values.is_empty();
        self.flag(&mut is_there)?;
        values.resize(if is_there { length } else { 0 }, 0.0);
        self.numbers(values)
    }

    /// A word that has to be the same in the file.
    pub(crate) fn expect(&mut self, expected: u64, problem: &str) -> SimResult<()> {
        let mut found = expected;
        self.raw(&mut found)?;
        if found == expected { Ok(()) } else { Err(SimError::Request(problem.to_owned())) }
    }

    pub(crate) fn mark(&mut self) -> SimResult<()> {
        self.expect(MARK, "this is no snapshot of a transient analysis, or one of another version")
    }

    /// The sum of everything so far, at the end.
    pub(crate) fn finish(&mut self) -> SimResult<()> {
        let sum = self.sum.0;
        self.expect(sum, "the snapshot is damaged: its sum is wrong")?;
        match &mut self.file {
            File::Read(file) => match file.read(&mut [0]) {
                Ok(0) => Ok(()),
                _ => Err(damaged("it goes on after its end")),
            },
            File::Write(file) => {
                file.flush().map_err(|error| SimError::Request(format!("the snapshot: {error}")))
            }
        }
    }
}

pub(crate) fn damaged(problem: &str) -> SimError {
    SimError::Request(format!("the snapshot is damaged: {problem}"))
}

/// The hash FNV-1a, here of whole words.
#[derive(Clone, Copy, Debug)]
struct Sum(u64);

impl Default for Sum {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Sum {
    fn add(&mut self, word: u64) {
        self.0 = (self.0 ^ word).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    }

    fn add_all(&mut self, values: &[f64]) {
        values.iter().for_each(|value| self.add(value.to_bits()));
    }
}

impl std::fmt::Write for Sum {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        text.bytes().for_each(|byte| self.add(u64::from(byte)));
        Ok(())
    }
}

/// Fails for a circuit whose devices keep more than the engine knows.
pub(crate) fn check(circuit: &Circuit) -> SimResult<()> {
    let recalls = circuit.recalls();
    let is_digital = |kind| kind == UnknownKind::Digital;
    let what = if let Some(recall) = recalls.first() {
        format!("what the model of `{}` remembers", recall.name())
    } else if circuit.topology.unknowns.iter().any(|info| is_digital(info.kind)) {
        "digital parts and Verilog".to_owned()
    } else if circuit.events.is_some() {
        "transmission lines and code models that remember something".to_owned()
    } else if circuit.batches.iter().any(|batch| batch.has_remarks()) {
        "models in Verilog-A that write texts or ask for time steps".to_owned()
    } else if circuit.detached.as_ref().is_some_and(|detached| detached.losses.is_some()) {
        "what `.losses` has added up".to_owned()
    } else if circuit.ratings.report.is_some() {
        "what `.ratings` has seen".to_owned()
    } else {
        return Ok(());
    };
    Err(SimError::Request(format!("a snapshot cannot keep {what}")))
}

/// What the names, the structure and the options of a circuit add up to.
pub(crate) fn structure(circuit: &Circuit) -> u64 {
    let mut sum = Sum::default();
    let topology = &circuit.topology;
    for info in &topology.unknowns {
        let _ = write!(sum, "{} {:?};", info.name, info.kind);
    }
    for (row, column) in &topology.entries {
        sum.add(u64::from(row.0) << 32 | u64::from(column.0));
    }
    let _ = write!(sum, "{:?} {} {}", circuit.options, topology.states, topology.charges);
    sum.0
}

/// What the netlist gives to the elements, and what the devices make of it at a solution, and at
/// other times from then on up to `stop` for the sake of the sources. The latter finds changes after
/// the netlist was read, and devices that compute something else now.
pub(crate) fn values(circuit: &Circuit, solution: &Solution, (time, stop): (f64, f64)) -> u64 {
    let mut sum = Sum::default();
    sum.add(circuit.identity);
    let mut evaluation = Evaluation::new(&circuit.topology);
    let begin = time;
    let sample = |index| begin + (stop - begin) * f64::from(index) / f64::from(SAMPLES);
    for time in (0..=SAMPLES).map(sample) {
        let conditions = Conditions { time, ..Conditions::new(circuit, true) };
        evaluation.run(&circuit.batches, &conditions.at(solution, false));
        for values in [&evaluation.f, &evaluation.q, &evaluation.g, &evaluation.c] {
            sum.add_all(values);
        }
        for batch in &circuit.batches {
            sum.add_all(&batch.next_breakpoint(time).into_iter().collect::<Vec<_>>());
        }
    }
    sum.0
}
