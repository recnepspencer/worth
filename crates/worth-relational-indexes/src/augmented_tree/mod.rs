//! Metered augmented AVL mechanics. The writer owns admission and publication.
mod edit;
mod native;
pub use native::{AugmentedIndexDenial, RelationalAugmentedIndex, RelationalAugmentedIndexDomain};

use core::cmp::Ordering;

#[derive(Clone, Copy, Debug)]
pub struct AugmentedNode<Id, Slot, Summary> {
    source: Slot,
    own_summary: Summary,
    summary: Summary,
    left: Option<Id>,
    right: Option<Id>,
    height: u8,
}

impl<Id: Copy, Slot: Copy, Summary> AugmentedNode<Id, Slot, Summary> {
    pub fn source(&self) -> Slot {
        self.source
    }

    pub fn children(&self) -> [Option<Id>; 2] {
        [self.left, self.right]
    }

    fn set_child(&mut self, side: usize, child: Option<Id>) {
        if side == 0 {
            self.left = child;
        } else {
            self.right = child;
        }
    }

    pub fn summary(&self) -> &Summary {
        &self.summary
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AugmentedTreeFault {
    DepthExceeded,
    MissingNode,
    DuplicateSlot,
}

/// Isolated writer for the metered tree. A refused edit may leave scratch
/// writes behind. Only publish from a writer whose entire edit succeeded.
pub trait AugmentedTreeEdit {
    type Id: Copy;
    type Slot: Copy + Ord;
    type Summary: Copy;
    type Error;

    fn checkpoint(&self, work: u64) -> Result<(), Self::Error>;
    fn refuse(&self, fault: AugmentedTreeFault) -> Self::Error;
    fn compare(&self, left: Self::Slot, right: Self::Slot) -> Result<Ordering, Self::Error>;
    fn fold(&self, parts: [Option<&Self::Summary>; 3]) -> Result<Self::Summary, Self::Error>;
    fn get(&self, id: Self::Id) -> Result<EditNode<Self>, Self::Error>;
    fn push(&mut self, node: EditNode<Self>) -> Result<Self::Id, Self::Error>;
    fn replace(&mut self, id: Self::Id, node: EditNode<Self>) -> Result<(), Self::Error>;
    fn remove(&mut self, id: Self::Id) -> Result<(), Self::Error>;
}

type EditNode<A> = AugmentedNode<
    <A as AugmentedTreeEdit>::Id,
    <A as AugmentedTreeEdit>::Slot,
    <A as AugmentedTreeEdit>::Summary,
>;

/// Insert a slot in logarithmically many writer operations.
pub fn augment_insert<A: AugmentedTreeEdit>(
    writer: &mut A,
    root: Option<A::Id>,
    slot: A::Slot,
    summary: A::Summary,
) -> Result<A::Id, A::Error> {
    edit::Editor(writer).insert(root, slot, summary)
}

/// Remove a slot in logarithmically many writer operations.
pub fn augment_remove<A: AugmentedTreeEdit>(
    writer: &mut A,
    root: Option<A::Id>,
    slot: A::Slot,
) -> Result<Option<A::Id>, A::Error> {
    edit::Editor(writer).remove(root, slot)
}

/// Fold present summaries in the given order, charging before every part.
/// An empty fold is represented by absence.
pub fn fold_copy_summaries<S: Copy, E>(
    parts: [Option<&S>; 3],
    mut checkpoint: impl FnMut(u64) -> Result<(), E>,
    mut combine: impl FnMut(&S, &S) -> Result<S, E>,
) -> Result<Option<S>, E> {
    let mut combined = None;
    for part in parts.into_iter().flatten() {
        checkpoint(1)?;
        combined = Some(match combined {
            None => *part,
            Some(ref current) => combine(current, part)?,
        });
    }
    Ok(combined)
}
