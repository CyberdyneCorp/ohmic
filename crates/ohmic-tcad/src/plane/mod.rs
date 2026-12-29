//! Devices in two dimensions: a section on a mesh of rectangles, with contacts that are sets of
//! its nodes.

mod cuts;
mod grid;
mod network;
mod section;
mod statics;
mod system;
mod wells;

pub(crate) use section::Section;
