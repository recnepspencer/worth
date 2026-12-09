//! One flag per node, in pages forks share: a fork copies one pointer, and
//! a branch copies one page, its table and the directory the first time it
//! changes a flag on that page after a fork. The verified cone walk reads
//! and raises them through [`NodeFlags`]. There is one flag per node slot,
//! so a node past the end is never asked about; it would read as lowered.

use std::ops::Index;

use crate::graph::paged::Paged;
use crate::kernel::NodeFlags;

#[derive(Clone, Default)]
pub(crate) struct Flags {
    bits: Paged<bool>,
}

impl Flags {
    pub(crate) fn len(&self) -> usize {
        self.bits.len()
    }

    pub(crate) fn push(&mut self, flag: bool) {
        self.bits.push(flag);
    }

    /// Sets the flag of `node`, copying nothing if it already is `flag`.
    pub(crate) fn set(&mut self, node: usize, flag: bool) {
        if self.flag(node) != flag
            && let Some(bit) = self.bits.get_mut(node)
        {
            *bit = flag;
        }
    }
}

impl NodeFlags for Flags {
    fn flag(&self, at: usize) -> bool {
        self.bits.get(at).copied().unwrap_or(false)
    }

    fn raise(&mut self, at: usize) {
        self.set(at, true);
    }
}

impl Index<usize> for Flags {
    type Output = bool;

    fn index(&self, node: usize) -> &bool {
        self.bits.get(node).unwrap_or(&false)
    }
}
