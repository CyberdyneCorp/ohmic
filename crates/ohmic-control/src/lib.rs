//! Runs the scripts between `.control` and `.endc` in ngspice netlists.
//!
//! [`Script::parse`] turns lines into a tree of commands and blocks, and an
//! [`Interpreter`] carries it out. Everything it knows about circuits comes
//! through the small [`Simulator`] trait, and its output goes to a
//! [`Console`], so scripts can be tested without a simulator.
//! [`NetlistSimulator`] is the one that runs on Ohmic.

mod date;
mod device;
mod expr;
mod kept_files;
mod lexer;
mod model_files;
mod netlist;
mod number;
mod pausing;
mod plot;
mod print;
mod run;
mod session;
mod simulator;
mod tree;
mod value;
mod variables;
mod write_access;

pub use lexer::{Line, Place};
pub use model_files::ModelFiles;
pub use netlist::NetlistSimulator;
pub use pausing::{Pausing, Stop};
pub use run::{Ending, Interpreter, Permissions, Report};
pub use session::{SCRIPT_SKIPPED, is_empty, script_lines};
pub use simulator::{Console, DeviceInfo, Outcome, Simulator, Switch, Usage};
pub use tree::Script;
pub use write_access::{WriteAccess, is_one_of};
