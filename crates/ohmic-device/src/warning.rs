//! Remarks that a device makes while it is built.

/// Something in the netlist that a device model accepts and leaves out, such
/// as a rating. The result does not depend on it; otherwise it is an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildWarning {
    /// The element that was being built.
    pub instance: String,
    /// The model card that holds the parameter. `None` for one of the element itself.
    pub model: Option<String>,
    /// The parameter, in lower case.
    pub parameter: String,
    /// What the user should know, in one sentence.
    pub message: String,
}
