//! Memory that a library keeps its data in.

use std::ffi::{CStr, c_void};
use std::sync::Arc;

/// Sixteen bytes with the strictest alignment that C types have.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(16))]
struct Block([u8; 16]);

/// The data of one instance or model. The library reads and writes it as it
/// likes; it starts out as zeros, as the interface asks.
///
/// Copies are independent. The only pointers inside lead to texts, which all
/// copies share, and to a [`Matrix`](super::Matrix), which are set again before
/// every use.
#[derive(Clone, Debug)]
pub(crate) struct Memory {
    blocks: Vec<Block>,
    /// Texts that parameters point to.
    texts: Vec<Arc<CStr>>,
    /// How long vectors over unknowns and over states have to be, so that the
    /// numbers in this memory lie inside them.
    pub(super) reach: (usize, usize),
}

/// Types for which every pattern of bytes is a value.
pub(super) trait Plain: Copy {}
impl Plain for u8 {}
impl Plain for u32 {}
impl Plain for *mut f64 {}

impl Memory {
    pub(super) fn new(size: usize) -> Self {
        // One block at least, so that the address is always a real one.
        let blocks = vec![Block([0; 16]); size.div_ceil(16).max(1)];
        Self { blocks, texts: Vec::new(), reach: (0, 0) }
    }

    /// The address to give to the library.
    pub(super) fn address(&mut self) -> *mut c_void {
        self.blocks.as_mut_ptr().cast()
    }

    /// Keeps a text alive as long as this memory and its copies.
    pub(super) fn keep(&mut self, text: &CStr) -> *const std::ffi::c_char {
        let text: Arc<CStr> = text.into();
        let address = text.as_ptr();
        self.texts.push(text);
        address
    }

    fn check<T>(&self, offset: usize) {
        let size = self.blocks.len() * size_of::<Block>();
        assert!(offset + size_of::<T>() <= size, "offset {offset} is outside {size} bytes");
    }

    pub(super) fn write<T: Plain>(&mut self, offset: usize, value: T) {
        self.check::<T>(offset);
        // SAFETY: the range was just checked, and any alignment is allowed.
        unsafe {
            self.blocks.as_mut_ptr().cast::<u8>().add(offset).cast::<T>().write_unaligned(value)
        };
    }

    pub(super) fn read<T: Plain>(&self, offset: usize) -> T {
        self.check::<T>(offset);
        // SAFETY: the range was just checked, any alignment is allowed, and
        // every pattern of bytes is a value of a `Plain` type.
        unsafe { self.blocks.as_ptr().cast::<u8>().add(offset).cast::<T>().read_unaligned() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_independent() {
        let mut first = Memory::new(20);
        assert_eq!(first.address() as usize % 16, 0);
        first.write(17, 7_u32);
        let mut second = first.clone();
        second.write(17, 8_u32);
        assert_eq!((first.read::<u32>(17), second.read::<u32>(17)), (7, 8));
        assert_eq!(first.read::<u8>(0), 0);
    }

    #[test]
    #[should_panic(expected = "outside")]
    fn access_outside_is_refused() {
        Memory::new(16).write(13, 0_u32);
    }
}
