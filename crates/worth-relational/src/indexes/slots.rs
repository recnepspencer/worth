//! Positional roots in declaration order. A head owns one handle. A batch
//! copies at most one bounded slice per visited node, even when many edits
//! hit the same leaf. Each leaf entry shares its concrete index separately.

use super::IndexSlot;
use std::sync::Arc;

const WIDTH: usize = 32;

// Keep a leaf of roots small even when an index holds several trees.
const _: () = assert!(size_of::<IndexSlot>() <= 2 * size_of::<usize>());

#[derive(Clone)]
pub(super) struct Slots {
    len: usize,
    root: Node,
}

#[derive(Clone)]
enum Node {
    Leaf(Arc<[IndexSlot]>),
    Branch { span: usize, children: Arc<[Node]> },
}

impl Slots {
    pub(super) fn new(slots: Vec<IndexSlot>) -> Self {
        let len = slots.len();
        let mut span = 1;
        while len.div_ceil(span) > WIDTH {
            span *= WIDTH;
        }
        Self {
            len,
            root: Node::build(&slots, span),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn get(&self, mut at: usize) -> Option<&IndexSlot> {
        let mut node = &self.root;
        loop {
            match node {
                Node::Leaf(slots) => return slots.get(at),
                Node::Branch { span, children } => {
                    node = children.get(at / span)?;
                    at %= span;
                }
            }
        }
    }

    pub(super) fn get_mut(&mut self, mut at: usize) -> Option<&mut IndexSlot> {
        let mut node = &mut self.root;
        loop {
            match node {
                Node::Leaf(slots) => return Arc::make_mut(slots).get_mut(at),
                Node::Branch { span, children } => {
                    node = Arc::make_mut(children).get_mut(at / *span)?;
                    at %= *span;
                }
            }
        }
    }
}

impl Node {
    // Each level consumes five bits of a position. One slice through 32
    // slots, two through 1024, at most ceil(usize::BITS / 5) in all.
    fn build(slots: &[IndexSlot], span: usize) -> Self {
        if span == 1 {
            Self::Leaf(slots.into())
        } else {
            Self::Branch {
                span,
                children: slots
                    .chunks(span)
                    .map(|chunk| Self::build(chunk, span / WIDTH))
                    .collect(),
            }
        }
    }
}
