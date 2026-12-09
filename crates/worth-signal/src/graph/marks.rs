//! The dirty cone: one mark per node, beside whether the node is eager, a
//! count of the marks raised, and a log of the lazy nodes marked since the
//! log was last emptied, all in pages forks share. Marked eager nodes need no log: the branch lists them
//! in its dirty eager set, which settlement already keeps. Whether any node
//! is marked is one comparison; listing the marked lazy nodes reads only
//! the log, never a clean node's flag. Marking an eager node writes its
//! flag alone, as before there was a log, and a lazy one also one log
//! entry; clearing writes the flag. The log empties for free when the last
//! lazy mark clears and is compacted once it grows past twice the lazy
//! marks, so it stays within a constant factor of them and a branch that
//! marks and settles one cone again and again allocates nothing once warm.
//! A fork copies one pointer per vector, and a branch copies a page, its
//! table and the directory the first time it writes there after a fork.
//! The verified cone walk reads and raises marks through [`NodeFlags`].

use std::ops::Index;

use crate::graph::paged::Paged;
use crate::kernel::{NodeFlags, PAGE};

/// One node's mark, beside its declared settlement so a mark needs one
/// page, not two.
#[derive(Clone, Copy, Default)]
struct Mark {
    marked: bool,
    /// Declared eager, so its marks go unlogged.
    eager: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Marks {
    nodes: Paged<Mark>,
    /// How many marks are raised, and how many of them on lazy nodes.
    marked: usize,
    lazy_marked: usize,
    /// Every marked lazy node in the first `logged` entries, in marking
    /// order; those entries may repeat a node or name one cleared since.
    /// The entries after them are spare, kept for the next marks.
    log: Paged<u32>,
    logged: usize,
}

impl Marks {
    /// How many nodes there are, marked or not.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Adds a node, not marked, declared `eager` or not.
    pub(crate) fn push(&mut self, eager: bool) {
        self.nodes.push(Mark {
            marked: false,
            eager,
        });
    }

    /// Declares the unmarked `node` anew, as `eager` or not.
    pub(crate) fn declare(&mut self, node: usize, eager: bool) {
        if self.nodes[node].eager != eager {
            self.nodes.get_mut(node).eager = eager;
        }
    }

    /// Whether `node` was last declared eager.
    pub(crate) fn declared_eager(&self, node: usize) -> bool {
        self.nodes[node].eager
    }

    /// Whether any node is marked.
    pub(crate) fn any(&self) -> bool {
        self.marked > 0
    }

    /// The marked lazy nodes, in node order: the logged nodes still marked
    /// and still lazy, sorted and each once. A logged slot may since have
    /// been vacated and taken by an eager node, which the dirty eager set
    /// lists instead. Costs O(m log m) for m marked lazy nodes, since the
    /// log holds at most twice them and one page more.
    pub(crate) fn lazy_sorted(&self) -> Vec<usize> {
        let mut marked: Vec<usize> = (0..self.logged)
            .map(|at| self.log[at] as usize)
            .filter(|node| {
                let mark = self.nodes[*node];
                mark.marked && !mark.eager
            })
            .collect();
        marked.sort_unstable();
        marked.dedup();
        marked
    }

    /// Marks or clears `node`, writing nothing if it already is `marked`.
    pub(crate) fn set(&mut self, node: usize, marked: bool) {
        let Mark { marked: was, eager } = self.nodes[node];
        let lazy = !eager;
        match (was, marked) {
            (false, true) => {
                self.nodes.get_mut(node).marked = true;
                self.marked += 1;
                if lazy {
                    self.lazy_marked += 1;
                    self.write(self.logged, node);
                    self.logged += 1;
                    self.bound();
                }
            }
            (true, false) => {
                self.nodes.get_mut(node).marked = false;
                self.marked -= 1;
                if lazy {
                    self.lazy_marked -= 1;
                    self.bound();
                }
            }
            _ => {}
        }
    }

    /// Empties the log once no lazy node is marked, and compacts one grown
    /// past twice the marked lazy nodes and a page. Each compaction at least
    /// halves the log, and the marks and clears since the last one pay for
    /// it.
    fn bound(&mut self) {
        if self.lazy_marked == 0 {
            self.logged = 0;
        } else if self.logged > 2 * self.lazy_marked + PAGE {
            self.compact();
        }
    }

    /// Rewrites the log as the marked lazy nodes, each once, in node order.
    fn compact(&mut self) {
        let marked = self.lazy_sorted();
        for (at, node) in marked.iter().enumerate() {
            self.write(at, *node);
        }
        self.logged = marked.len();
    }

    fn write(&mut self, at: usize, node: usize) {
        let entry = node as u32;
        match at < self.log.len() {
            true => *self.log.get_mut(at) = entry,
            false => self.log.push(entry),
        }
    }

    /// Whether the counts are the marks raised, the log names every lazy
    /// node marked, and the log is within its bound.
    pub(crate) fn log_agrees(&self) -> bool {
        let raised = self.nodes.iter().filter(|mark| mark.marked).count();
        let lazy_raised = self
            .nodes
            .iter()
            .filter(|mark| mark.marked && !mark.eager)
            .count();
        let bounded = self.logged <= 2 * self.lazy_marked + PAGE;
        raised == self.marked
            && lazy_raised == self.lazy_marked
            && self.lazy_sorted().len() == self.lazy_marked
            && bounded
    }
}

impl NodeFlags for Marks {
    fn flag(&self, at: usize) -> bool {
        self.nodes[at].marked
    }

    fn raise(&mut self, at: usize) {
        self.set(at, true);
    }
}

impl Index<usize> for Marks {
    type Output = bool;

    fn index(&self, node: usize) -> &bool {
        &self.nodes[node].marked
    }
}
