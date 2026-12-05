//! Rank-addressed AVL sequence for persistent index buckets.
use std::{cmp::Ordering, sync::Arc};

type Link<R> = Option<Arc<Node<R>>>;

#[derive(Debug)]
pub(super) struct RowTree<R>(Link<R>);

#[derive(Debug)]
struct Node<R> {
    row: Arc<R>,
    left: RowTree<R>,
    right: RowTree<R>,
    len: usize,
    height: u8,
}

impl<R> Clone for Node<R> {
    fn clone(&self) -> Self {
        Self {
            row: self.row.clone(),
            left: self.left.clone(),
            right: self.right.clone(),
            len: self.len,
            height: self.height,
        }
    }
}

impl<R> Clone for RowTree<R> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<R> Default for RowTree<R> {
    fn default() -> Self {
        Self(None)
    }
}

impl<R> RowTree<R> {
    pub(super) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |node| node.len)
    }

    fn height(&self) -> u8 {
        self.0.as_ref().map_or(0, |node| node.height)
    }

    pub(super) fn try_from_rows<E>(
        rows: &mut impl Iterator<Item = Result<Arc<R>, E>>,
        len: usize,
    ) -> Result<Self, E> {
        if len == 0 {
            return Ok(Self::default());
        }
        let left = Self::try_from_rows(rows, len / 2)?;
        let row = rows.next().expect("exact row count")?;
        let right = Self::try_from_rows(rows, len - len / 2 - 1)?;
        Ok(Self(Some(Arc::new(Node::new(row, left, right)))))
    }

    pub(super) fn get(&self, mut index: usize) -> Option<&Arc<R>> {
        let mut tree = self;
        while let Some(node) = tree.0.as_deref() {
            let rank = node.left.len();
            match index.cmp(&rank) {
                Ordering::Less => tree = &node.left,
                Ordering::Equal => return Some(&node.row),
                Ordering::Greater => {
                    index -= rank + 1;
                    tree = &node.right;
                }
            }
        }
        None
    }

    pub(super) fn seek<E>(
        &self,
        mut compare: impl FnMut(&R) -> Result<Ordering, E>,
    ) -> Result<Result<(usize, &R), usize>, E> {
        let mut tree = self;
        let mut start = 0;
        while let Some(node) = tree.0.as_deref() {
            let rank = start + node.left.len();
            match compare(&node.row)? {
                Ordering::Greater => tree = &node.left,
                Ordering::Equal => return Ok(Ok((rank, &node.row))),
                Ordering::Less => {
                    start = rank + 1;
                    tree = &node.right;
                }
            }
        }
        Ok(Err(start))
    }

    pub(super) fn row_mut(&mut self, index: usize) -> &mut Arc<R> {
        let node = Arc::make_mut(self.0.as_mut().expect("row index in bounds"));
        let rank = node.left.len();
        match index.cmp(&rank) {
            Ordering::Less => node.left.row_mut(index),
            Ordering::Equal => &mut node.row,
            Ordering::Greater => node.right.row_mut(index - rank - 1),
        }
    }

    pub(super) fn insert(&mut self, index: usize, row: Arc<R>) {
        let Some(node) = self.0.as_mut() else {
            assert_eq!(index, 0);
            self.0 = Some(Arc::new(Node::new(row, Self::default(), Self::default())));
            return;
        };
        let node = Arc::make_mut(node);
        let rank = node.left.len();
        if index <= rank {
            node.left.insert(index, row);
        } else {
            node.right.insert(index - rank - 1, row);
        }
        self.rebalance();
    }

    pub(super) fn remove(&mut self, index: usize) -> Arc<R> {
        let node = Arc::make_mut(self.0.as_mut().expect("row index in bounds"));
        let rank = node.left.len();
        let removed = match index.cmp(&rank) {
            Ordering::Less => node.left.remove(index),
            Ordering::Greater => node.right.remove(index - rank - 1),
            Ordering::Equal => {
                if node.left.0.is_none() {
                    let row = node.row.clone();
                    *self = std::mem::take(&mut node.right);
                    return row;
                }
                if node.right.0.is_none() {
                    let row = node.row.clone();
                    *self = std::mem::take(&mut node.left);
                    return row;
                }
                let successor = node.right.remove(0);
                std::mem::replace(&mut node.row, successor)
            }
        };
        self.rebalance();
        removed
    }

    fn rebalance(&mut self) {
        let node = Arc::make_mut(self.0.as_mut().expect("edited subtree"));
        node.measure();
        let balance = node.balance();
        if balance > 1 {
            if node.left.0.as_ref().expect("taller left child").balance() < 0 {
                node.left.rotate(false);
            }
            self.rotate(true);
        } else if balance < -1 {
            if node.right.0.as_ref().expect("taller right child").balance() > 0 {
                node.right.rotate(true);
            }
            self.rotate(false);
        }
    }

    fn rotate(&mut self, right: bool) {
        let mut root = self.0.take().expect("rotation root");
        let root_node = Arc::make_mut(&mut root);
        let mut pivot = root_node.child(right).0.take().expect("rotation pivot");
        let pivot_node = Arc::make_mut(&mut pivot);
        *root_node.child(right) = std::mem::take(pivot_node.child(!right));
        root_node.measure();
        pivot_node.child(!right).0 = Some(root);
        pivot_node.measure();
        self.0 = Some(pivot);
    }

    pub(super) fn iter(&self) -> RowIter<'_, R> {
        RowIter {
            front: Cursor {
                stack: Default::default(),
                next: self.0.as_deref(),
            },
            back: Cursor {
                stack: Default::default(),
                next: self.0.as_deref(),
            },
            remaining: self.len(),
        }
    }

    pub(super) fn node_bytes() -> usize {
        worth_foundational::allocation_layout::arc_bytes::<Node<R>>().expect("sized Arc layout")
    }
}

impl<R> Node<R> {
    fn new(row: Arc<R>, left: RowTree<R>, right: RowTree<R>) -> Self {
        let mut node = Self {
            row,
            left,
            right,
            len: 0,
            height: 0,
        };
        node.measure();
        node
    }

    fn measure(&mut self) {
        self.len = 1 + self.left.len() + self.right.len();
        self.height = 1 + self.left.height().max(self.right.height());
    }

    fn balance(&self) -> i16 {
        i16::from(self.left.height()) - i16::from(self.right.height())
    }

    fn child(&mut self, left: bool) -> &mut RowTree<R> {
        if left {
            &mut self.left
        } else {
            &mut self.right
        }
    }
}

struct Cursor<'a, R> {
    // An AVL tree with at most usize::MAX entries has height below twice
    // the address width. Walking rows requires no heap scratch.
    stack: smallvec::SmallVec<[&'a Node<R>; 128]>,
    next: Option<&'a Node<R>>,
}

impl<'a, R> Cursor<'a, R> {
    fn advance(&mut self, forward: bool) -> Option<&'a R> {
        while let Some(node) = self.next {
            self.stack.push(node);
            self.next = if forward { &node.left } else { &node.right }.0.as_deref();
        }
        let node = self.stack.pop()?;
        self.next = if forward { &node.right } else { &node.left }.0.as_deref();
        Some(&node.row)
    }
}

pub struct RowIter<'a, R> {
    front: Cursor<'a, R>,
    back: Cursor<'a, R>,
    remaining: usize,
}

impl<'a, R> Iterator for RowIter<'a, R> {
    type Item = &'a R;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining = self.remaining.checked_sub(1)?;
        self.front.advance(true)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl<R> DoubleEndedIterator for RowIter<'_, R> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.remaining = self.remaining.checked_sub(1)?;
        self.back.advance(false)
    }
}

impl<R> ExactSizeIterator for RowIter<'_, R> {}

#[cfg(test)]
mod verification;
