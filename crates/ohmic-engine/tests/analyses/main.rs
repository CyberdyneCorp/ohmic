//! Runs every analysis on small devices whose behaviour is known exactly.

// The attribute lets helper functions, not only tests, unwrap and panic.
#[cfg(test)]
mod dc;
#[cfg(test)]
mod devices;
#[cfg(test)]
mod net;
#[cfg(test)]
mod op;
#[cfg(test)]
mod pauses;
#[cfg(test)]
mod small_signal;
#[cfg(test)]
mod transient;
