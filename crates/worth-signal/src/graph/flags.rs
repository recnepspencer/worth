//! One flag per node, in pages forks share: a fork copies one pointer, and
//! a branch copies one page, its table and the directory the first time it
//! changes a flag on that page after a fork. The verified cone walk reads
//! and raises them through [`NodeFlags`].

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
        if self.bits[node] != flag {
            *self.bits.get_mut(node) = flag;
        }
    }
}

impl NodeFlags for Flags {
    fn flag(&self, at: usize) -> bool {
        self.bits[at]
    }

    fn raise(&mut self, at: usize) {
        self.set(at, true);
    }
}

impl Index<usize> for Flags {
    type Output = bool;

    fn index(&self, node: usize) -> &bool {
        &self.bits[node]
    }
}
