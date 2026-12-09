//! In-order iteration that loads one node per level at a time and lets each
//! go once it is read.

use std::sync::Arc;

use crate::child::Link;
use crate::node::{Body, Node};
use crate::store::NodeStore;
use crate::summary::Summary;
use crate::tree::PTree;

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    /// Every entry in key order. A load failure ends the iteration with
    /// that error.
    pub fn iter(&self) -> Iter<'_, K, V, S, N> {
        Iter {
            store: &self.store,
            start: self.root.as_ref().map(|root| &root.link),
            stack: Vec::new(),
        }
    }
}

/// Entries in key order, each cloned out of its node.
pub struct Iter<'a, K, V, S, N: NodeStore<K, V, S>> {
    store: &'a N,
    start: Option<&'a Link<K, V, S, N::Handle>>,
    /// The path to the next entry: each node with the index read next.
    stack: Vec<(Arc<Node<K, V, S, N::Handle>>, usize)>,
}

impl<K, V, S, N> Iterator for Iter<'_, K, V, S, N>
where
    K: Clone,
    V: Clone,
    N: NodeStore<K, V, S>,
{
    type Item = Result<(K, V), N::Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(root) = self.start.take()
            && let Err(error) = self.descend(root)
        {
            return Some(Err(error));
        }
        loop {
            let (node, at) = self.stack.last_mut()?;
            let step = match &node.body {
                Body::Leaf(entries) => entries.get(*at).cloned().map(Step::Yield),
                Body::Branch(children) => children
                    .get(*at)
                    .map(|child| Step::Enter(child.link.clone())),
            };
            *at += 1;
            match step {
                Some(Step::Yield(entry)) => return Some(Ok(entry)),
                Some(Step::Enter(link)) => {
                    if let Err(error) = self.descend(&link) {
                        return Some(Err(error));
                    }
                }
                None => {
                    self.stack.pop();
                }
            }
        }
    }
}

/// What the node on top of the path offers next.
enum Step<K, V, S, H> {
    Yield((K, V)),
    Enter(Link<K, V, S, H>),
}

impl<K, V, S, N: NodeStore<K, V, S>> Iter<'_, K, V, S, N> {
    /// Enters the node behind `link`; on failure the iteration is over.
    fn descend(&mut self, link: &Link<K, V, S, N::Handle>) -> Result<(), N::Error> {
        match link.shared(self.store) {
            Ok(node) => {
                self.stack.push((node, 0));
                Ok(())
            }
            Err(error) => {
                self.stack.clear();
                Err(error)
            }
        }
    }
}
