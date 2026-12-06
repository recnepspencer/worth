//! Persistent B+ tree of bounded posting blocks for one term.
use smallvec::SmallVec;
use std::sync::Arc;

use super::{
    bm25_topk::Bm25BlockSummary,
    posting_index::{PostingBlock, PostingEntry, POSTING_BLOCK_SIZE},
};

const FANOUT: usize = 16;
const MIN_CHILDREN: usize = FANOUT / 2;
type Link<R> = Arc<PostingTree<R>>;
type Children<R> = SmallVec<[Link<R>; FANOUT]>;

#[derive(Debug)]
pub(super) struct PostingTree<R> {
    pub bounds: (R, R),
    pub summary: Bm25BlockSummary,
    pub block_count: usize,
    pub node: PostingNode<R>,
}

#[derive(Debug)]
pub(super) enum PostingNode<R> {
    Leaf(PostingBlock<R>),
    Branch(Children<R>),
}

impl<R: Copy + Ord> PostingTree<R> {
    pub fn leaf(block: PostingBlock<R>) -> Link<R> {
        Arc::new(Self {
            bounds: (
                block.entries[0].row_id,
                block.entries[block.entries.len() - 1].row_id,
            ),
            summary: block.summary,
            block_count: 1,
            node: PostingNode::Leaf(block),
        })
    }

    fn branch(children: Children<R>) -> Link<R> {
        let summary = children
            .iter()
            .fold(Bm25BlockSummary::default(), |current, child| {
                join_summary(current, child.summary)
            });
        Arc::new(Self {
            bounds: (children[0].bounds.0, children[children.len() - 1].bounds.1),
            summary,
            block_count: children.iter().map(|child| child.block_count).sum(),
            node: PostingNode::Branch(children),
        })
    }

    /// Replace a single path, inserting a sibling only for a split.
    pub fn insert(&self, entry: PostingEntry<R>) -> Link<R> {
        let (left, split) = self.insert_split(entry);
        match split {
            Some(right) => Self::branch([left, right].into_iter().collect()),
            None => left,
        }
    }

    fn insert_split(&self, entry: PostingEntry<R>) -> (Link<R>, Option<Link<R>>) {
        match &self.node {
            PostingNode::Leaf(block) => Self::insert_leaf(block, entry),
            PostingNode::Branch(children) => {
                let position = child_position(children, entry.row_id);
                let (updated, split) = children[position].insert_split(entry);
                let mut children = children.clone();
                children[position] = updated;
                if let Some(split) = split {
                    return insert_child(children, position + 1, split);
                }
                (Self::branch(children), None)
            }
        }
    }

    fn insert_leaf(block: &PostingBlock<R>, entry: PostingEntry<R>) -> (Link<R>, Option<Link<R>>) {
        let (position, tail_start) = match block
            .entries
            .binary_search_by_key(&entry.row_id, |value| value.row_id)
        {
            Ok(position) => (position, position + 1),
            Err(position) => (position, position),
        };
        let (head, tail) = (&block.entries[..position], &block.entries[tail_start..]);
        let len = head.len() + 1 + tail.len();
        let mut entries = head
            .iter()
            .copied()
            .chain(std::iter::once(entry))
            .chain(tail.iter().copied());
        let left_len = if len > POSTING_BLOCK_SIZE {
            len / 2
        } else {
            len
        };
        let left = Self::copy_leaf(entries.by_ref().take(left_len), left_len);
        let right = (left_len < len).then(|| Self::copy_leaf(entries, len - left_len));
        (left, right)
    }

    // Each leaf is immutable. Allocate its final extent directly so historical
    // roots never retain capacity for an insertion that must copy the leaf.
    fn copy_leaf(entries: impl Iterator<Item = PostingEntry<R>>, len: usize) -> Link<R> {
        let mut block = Vec::with_capacity(len);
        block.extend(entries);
        Self::leaf(PostingBlock::from_entries(block))
    }

    /// Copy one path and, on underflow, at most one sibling at each level.
    pub fn remove(self: &Arc<Self>, row: R) -> Option<Link<R>> {
        let next = self.remove_at(row)?;
        if let PostingNode::Branch(children) = &next.node
            && children.len() == 1
        {
            return Some(Arc::clone(&children[0]));
        }
        Some(next)
    }

    fn remove_at(self: &Arc<Self>, row: R) -> Option<Link<R>> {
        if row < self.bounds.0 || self.bounds.1 < row {
            return Some(Arc::clone(self));
        }
        match &self.node {
            PostingNode::Leaf(block) => {
                let Ok(position) = block
                    .entries
                    .binary_search_by_key(&row, |entry| entry.row_id)
                else {
                    return Some(Arc::clone(self));
                };
                if block.entries.len() == 1 {
                    return None;
                }
                let entries = block.entries[..position]
                    .iter()
                    .chain(&block.entries[position + 1..])
                    .copied();
                Some(Self::copy_leaf(entries, block.entries.len() - 1))
            }
            PostingNode::Branch(children) => {
                let mut children = children.clone();
                let position = child_position(&children, row);
                match children[position].remove_at(row) {
                    Some(updated) => {
                        children[position] = updated;
                        repair_underflow(&mut children, position);
                    }
                    None => {
                        children.remove(position);
                    }
                }
                Some(Self::branch(children))
            }
        }
    }

    pub fn find<E>(
        &self,
        row: R,
        checkpoint: &mut impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Option<&PostingEntry<R>>, E> {
        checkpoint(1)?;
        if row < self.bounds.0 || self.bounds.1 < row {
            return Ok(None);
        }
        match &self.node {
            PostingNode::Leaf(block) => {
                let position = block
                    .entries
                    .binary_search_by_key(&row, |entry| entry.row_id)
                    .ok();
                Ok(position.map(|position| &block.entries[position]))
            }
            PostingNode::Branch(children) => {
                children[child_position(children, row)].find(row, checkpoint)
            }
        }
    }

    /// Join summaries of covered nodes. Only the two boundary paths descend.
    pub fn overlapping_summary<E>(
        &self,
        bounds: (R, R),
        checkpoint: &mut impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Bm25BlockSummary, E> {
        checkpoint(1)?;
        let (first, last) = bounds;
        if self.bounds.1 < first || last < self.bounds.0 {
            return Ok(Bm25BlockSummary::default());
        }
        if first <= self.bounds.0 && self.bounds.1 <= last {
            return Ok(self.summary);
        }
        match &self.node {
            PostingNode::Leaf(_) => Ok(self.summary),
            PostingNode::Branch(children) => {
                let mut summary = Bm25BlockSummary::default();
                for child in children {
                    summary = join_summary(summary, child.overlapping_summary(bounds, checkpoint)?);
                }
                Ok(summary)
            }
        }
    }

    pub fn from_ordered_blocks(mut blocks: Vec<Link<R>>) -> Link<R> {
        while blocks.len() > 1 {
            let parents = blocks.len().div_ceil(FANOUT);
            let width = blocks.len() / parents;
            let wide = blocks.len() % parents;
            let mut children = blocks.into_iter();
            blocks = (0..parents)
                .map(|position| {
                    Self::branch(
                        children
                            .by_ref()
                            .take(width + usize::from(position < wide))
                            .collect(),
                    )
                })
                .collect();
        }
        blocks.pop().expect("nonempty posting list")
    }

    pub fn blocks(&self) -> PostingBlocks<'_, R> {
        PostingBlocks {
            pending: smallvec::smallvec![self],
        }
    }
}

fn child_position<R: Copy + Ord>(children: &[Link<R>], row: R) -> usize {
    children
        .partition_point(|child| child.bounds.1 < row)
        .min(children.len() - 1)
}

fn insert_child<R: Copy + Ord>(
    mut children: Children<R>,
    position: usize,
    child: Link<R>,
) -> (Link<R>, Option<Link<R>>) {
    if children.len() < FANOUT {
        children.insert(position, child);
        return (PostingTree::branch(children), None);
    }
    let mut right: Children<R> = children.drain(MIN_CHILDREN..).collect();
    if position < MIN_CHILDREN {
        children.insert(position, child);
    } else {
        right.insert(position - MIN_CHILDREN, child);
    }
    (
        PostingTree::branch(children),
        Some(PostingTree::branch(right)),
    )
}

fn repair_underflow<R: Copy + Ord>(children: &mut Children<R>, position: usize) {
    let PostingNode::Branch(underfull) = &children[position].node else {
        return;
    };
    if underfull.len() >= MIN_CHILDREN {
        return;
    }
    // A child can underflow only under a branch that previously held at least
    // two children. Combine its ordered entries with the nearest neighbor.
    let left = position.saturating_sub(1);
    let right = left + 1;
    let PostingNode::Branch(left_children) = &children[left].node else {
        unreachable!("siblings have the same depth");
    };
    let PostingNode::Branch(right_children) = &children[right].node else {
        unreachable!("siblings have the same depth");
    };
    let combined = left_children.iter().chain(right_children.iter()).cloned();
    let count = left_children.len() + right_children.len();
    if count <= FANOUT {
        children[left] = PostingTree::branch(combined.collect());
        children.remove(right);
    } else {
        let (new_left, new_right) = (
            PostingTree::branch(combined.clone().take(count / 2).collect()),
            PostingTree::branch(combined.skip(count / 2).collect()),
        );
        children[left] = new_left;
        children[right] = new_right;
    }
}

fn join_summary(left: Bm25BlockSummary, right: Bm25BlockSummary) -> Bm25BlockSummary {
    if left.doc_count == 0 {
        return right;
    }
    if right.doc_count == 0 {
        return left;
    }
    Bm25BlockSummary {
        max_tf: left.max_tf.max(right.max_tf),
        min_doc_len: left.min_doc_len.min(right.min_doc_len),
        doc_count: left.doc_count + right.doc_count,
    }
}

pub struct PostingBlocks<'a, R> {
    pending: SmallVec<[&'a PostingTree<R>; 1]>,
}

impl<'a, R> Iterator for PostingBlocks<'a, R> {
    type Item = &'a PostingBlock<R>;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(tree) = self.pending.pop() {
            match &tree.node {
                PostingNode::Leaf(block) => return Some(block),
                PostingNode::Branch(children) => {
                    self.pending.extend(children.iter().rev().map(Arc::as_ref));
                }
            }
        }
        None
    }
}
