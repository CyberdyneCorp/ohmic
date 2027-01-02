//! Stable codes of the diagnostics this crate reports. Codes below 0400
//! belong to [`ohmic_syntax::code`].

/// An included file cannot be read.
pub const UNREADABLE: &str = "E0401";
/// Files include each other in a circle.
pub const INCLUDE_CYCLE: &str = "E0402";
/// A library has no section with this name.
pub const UNKNOWN_SECTION: &str = "E0403";
/// Includes nest too deeply or are too many.
pub const INCLUDE_LIMIT: &str = "E0404";
/// An `.include`, `.lib` or `.endl` is malformed or has no partner.
pub const BAD_INCLUDE: &str = "E0405";
/// Models from a file cannot be used.
pub const OUTSIDE_LIBRARY: &str = "E0406";
/// Library sections that only `.lib file section` reads.
pub const SECTIONS_SKIPPED: &str = "W0401";
/// A model from a file has the name of a built-in model type.
pub const HIDDEN_MODEL: &str = "W0402";
/// A file has the name in upper and lower case that differ from the netlist.
pub const OTHER_CASE: &str = "W0403";
/// A compiled model of ngspice has no Verilog-A source to take its place, or several.
pub const NO_SOURCE: &str = "W0404";

/// Parameters depend on each other in a circle.
pub const PARAMETER_CYCLE: &str = "E0501";
/// A model, subcircuit or function is defined twice.
pub const DUPLICATE_DEFINITION: &str = "E0502";
/// A value was given for a parameter the netlist does not define.
pub const UNKNOWN_OVERRIDE: &str = "E0503";
/// A parameter has the name of a simulation variable.
pub const RESERVED_NAME: &str = "E0504";
/// A later `.param` replaces an earlier one.
pub const PARAMETER_REPLACED: &str = "W0501";
/// A second definition of a model has no effect.
pub const DEFINITION_IGNORED: &str = "W0502";

/// An element type that does not exist or is not supported.
pub const UNKNOWN_ELEMENT: &str = "E0601";
/// An element lacks nodes, a value or a model.
pub const INCOMPLETE_ELEMENT: &str = "E0602";
/// An element, model or subcircuit has no such parameter.
pub const UNKNOWN_PARAMETER: &str = "E0603";
/// More arguments than the statement can use.
pub const TRAILING_TEXT: &str = "E0604";
/// A value is malformed or outside its range.
pub const BAD_VALUE: &str = "E0605";
/// A model is not defined.
pub const UNKNOWN_MODEL: &str = "E0606";
/// A model has a type that does not fit or is not supported.
pub const WRONG_MODEL: &str = "E0607";
/// A subcircuit is not defined.
pub const UNKNOWN_SUBCIRCUIT: &str = "E0608";
/// An instance connects the wrong number of nodes.
pub const WRONG_PORTS: &str = "E0609";
/// A statement refers to an element that does not exist or has no current.
pub const BAD_REFERENCE: &str = "E0610";
/// Two elements have the same name.
pub const DUPLICATE_ELEMENT: &str = "E0611";
/// Subcircuits nest too deeply or make too many elements.
pub const CIRCUIT_LIMIT: &str = "E0612";
/// Known SPICE syntax that is not supported.
pub const UNSUPPORTED: &str = "E0613";
/// The device models rejected an element.
pub const REJECTED_ELEMENT: &str = "E0614";
/// A voltage is read at a node that nothing connects to.
pub const UNKNOWN_NODE: &str = "E0615";
/// The netlist has no elements.
pub const EMPTY_CIRCUIT: &str = "E0616";
/// Loading was cancelled, for example because it took too long.
pub const LOADING_STOPPED: &str = "E0617";
/// No bin of a model is for the size of the element.
pub const NO_BIN: &str = "E0618";
/// A parameter that cannot change the result, such as a rating, was ignored.
pub const INFORMATION_IGNORED: &str = "W0601";
/// A source value was changed to a legal one, or its time points coincide.
pub const WAVEFORM_ADJUSTED: &str = "W0602";
/// A model parameter that is not given has another default in this dialect.
pub const OTHER_DEFAULT: &str = "W0603";
/// One statement gives a parameter more than once.
pub const REPEATED_PARAMETER: &str = "W0604";
/// A node that only the ports of subcircuits name.
pub const UNUSED_NODE: &str = "W0605";
/// Coupled inductors give more energy than they take.
pub const GIVES_ENERGY: &str = "W0606";

/// A net or pin of a file with parasitics does not fit the netlist, or the other way round.
pub const PARASITICS_UNUSED: &str = "W0607";

/// A statement with an unknown keyword.
pub const UNKNOWN_COMMAND: &str = "E0701";
/// A SPICE statement that is not supported.
pub const UNSUPPORTED_COMMAND: &str = "E0702";
/// The arguments of a statement are wrong.
pub const BAD_COMMAND: &str = "E0703";
/// A statement that has no effect here.
pub const COMMAND_IGNORED: &str = "W0701";
/// An option that is not known.
pub const UNKNOWN_OPTION: &str = "W0702";
/// A SPICE option that has no effect here.
pub const OPTION_IGNORED: &str = "W0703";
/// Something requested as output does not exist or is not supported.
pub const UNKNOWN_OUTPUT: &str = "W0704";
/// An initial voltage is given for a node that does not exist.
pub const UNKNOWN_INITIAL_NODE: &str = "W0705";
/// An analysis replaces the gate charge of MESFETs and of MOS transistors of level 1 to 3.
pub const GATE_CHARGE: &str = "W0706";
/// An analysis uses more points than were asked for.
pub const MORE_POINTS: &str = "W0707";
/// The file of a tuner ends below frequencies that an analysis needs.
pub const TUNER_ENDS: &str = "W0708";
/// The efficiency of a load-pull leaves the power of a source out.
pub const POWER_LEFT_OUT: &str = "W0709";
/// The results of a small-signal analysis have a current or voltage at the operating point.
pub const VALUE_AT_REST: &str = "W0710";
