//! Wire form and read surface of a receipt's checked parents.
//!
//! The wire form is the ordered list itself. Decoding refuses a third parent
//! or a repeated one at the element that breaks the rule, before any receipt
//! holds it.
//!
//! An external crate reads parents and builds them through the checked doors.
//!
//! ```
//! use worth_relational_contracts::internal_port::history::data::{
//!     coordinates::CommitId, receipt_parents::ReceiptParents,
//! };
//! let parents = ReceiptParents::merge(CommitId(7), CommitId(4)).unwrap();
//! assert_eq!(parents.mainline(), Some(CommitId(7)));
//! assert_eq!(parents.merge_source(), Some(CommitId(4)));
//! assert_eq!(parents.as_slice().to_vec(), [CommitId(7), CommitId(4)]);
//! ```
//!
//! It cannot write the representation.
//!
//! ```compile_fail,E0451
//! use worth_relational_contracts::internal_port::history::data::{
//!     coordinates::CommitId, receipt_parents::ReceiptParents,
//! };
//! let checked = ReceiptParents::merge(CommitId(7), CommitId(4)).unwrap();
//! let _ = ReceiptParents { shape: todo!(), ..checked };
//! ```
//!
//! Nor can it grow the list a receipt already holds.
//!
//! ```
//! use worth_relational_contracts::internal_port::history::data::{
//!     commit_receipt::RelationalCommitReceipt, coordinates::CommitId,
//! };
//! fn extend(receipt: &RelationalCommitReceipt) -> Vec<CommitId> {
//!     let mut copied = receipt.parents.as_slice().to_vec();
//!     copied.push(CommitId(9));
//!     copied
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use worth_relational_contracts::internal_port::history::data::{
//!     commit_receipt::RelationalCommitReceipt, coordinates::CommitId,
//! };
//! fn extend(receipt: &mut RelationalCommitReceipt) {
//!     receipt.parents.push(CommitId(9));
//! }
//! ```

mod kernel;

pub use kernel::{ReceiptParents, ReceiptParentsError};

use super::coordinates::CommitId;
use serde::de::{Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

impl fmt::Display for ReceiptParentsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateParent { parent } => {
                write!(formatter, "commit {} is listed twice as a parent", parent.0)
            }
            Self::TooManyParents => formatter.write_str("a commit has at most two parents"),
        }
    }
}

impl std::error::Error for ReceiptParentsError {}

/// A root commit's parents, or an ordinary commit's one parent.
impl From<Option<CommitId>> for ReceiptParents {
    fn from(parent: Option<CommitId>) -> Self {
        parent.map_or_else(Self::empty, Self::single)
    }
}

impl TryFrom<Vec<CommitId>> for ReceiptParents {
    type Error = ReceiptParentsError;

    fn try_from(ids: Vec<CommitId>) -> Result<Self, Self::Error> {
        Self::from_ordered(&ids)
    }
}

/// Reads as the ordered parent list. There is no mutable counterpart.
impl std::ops::Deref for ReceiptParents {
    type Target = [CommitId];

    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl<'parents> IntoIterator for &'parents ReceiptParents {
    type Item = &'parents CommitId;
    type IntoIter = std::slice::Iter<'parents, CommitId>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl PartialEq<Vec<CommitId>> for ReceiptParents {
    fn eq(&self, ids: &Vec<CommitId>) -> bool {
        self.as_slice() == ids.as_slice()
    }
}

impl<const COUNT: usize> PartialEq<[CommitId; COUNT]> for ReceiptParents {
    fn eq(&self, ids: &[CommitId; COUNT]) -> bool {
        self.as_slice() == ids.as_slice()
    }
}

impl Serialize for ReceiptParents {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ReceiptParents {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(OrderedParents)
    }
}

struct OrderedParents;

impl<'de> Visitor<'de> for OrderedParents {
    type Value = ReceiptParents;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("at most two distinct parent commits")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut ids: A) -> Result<Self::Value, A::Error> {
        let mut parents = ReceiptParents::empty();
        while let Some(next) = ids.next_element()? {
            parents = parents.followed_by(next).map_err(A::Error::custom)?;
        }
        Ok(parents)
    }
}
