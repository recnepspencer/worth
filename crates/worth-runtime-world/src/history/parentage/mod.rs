mod ancestry;
mod directed_patch;
mod merge_parents;
mod ordinary_parent;

pub(crate) use ancestry::CompositeCommitAncestry;
pub(crate) use directed_patch::DirectedPatch;
pub use directed_patch::{DirectedPatchId, PatchDirection};
pub use merge_parents::MergeParents;
pub use ordinary_parent::OrdinaryParent;
