//! The release fence: whether a committed change set discloses anything new
//! to an audience, decided before any wake reaches it.

use worth_value::Value;

use crate::disclosure::{Disclosure, RowShape};
use crate::facts::RowRef;
use crate::Error;

/// One row a commit wrote or deleted, with its values before and after.
#[derive(Clone, Copy, Debug)]
pub struct RowChange<'a> {
    row: RowRef,
    shape: &'a RowShape,
    before: Option<&'a [Value]>,
    after: Option<&'a [Value]>,
}

impl<'a> RowChange<'a> {
    pub fn inserted(row: RowRef, shape: &'a RowShape, after: &'a [Value]) -> Self {
        Self {
            row,
            shape,
            before: None,
            after: Some(after),
        }
    }

    pub fn updated(
        row: RowRef,
        shape: &'a RowShape,
        before: &'a [Value],
        after: &'a [Value],
    ) -> Self {
        Self {
            row,
            shape,
            before: Some(before),
            after: Some(after),
        }
    }

    pub fn deleted(row: RowRef, shape: &'a RowShape, before: &'a [Value]) -> Self {
        Self {
            row,
            shape,
            before: Some(before),
            after: None,
        }
    }

    pub fn row(&self) -> RowRef {
        self.row
    }
}

/// Decides, before any `.on_dirty` callback, frame, cursor or withdrawal is
/// released, whether a commit changed what an audience observes.
///
/// Each changed row is projected through the disclosure before the commit and
/// the disclosure after it, as [`Disclosure::project_observed`] sees it; the
/// audience is woken only if some projection differs. A commit that touched
/// only hidden rows or withheld fields, setting or clearing them, wakes no
/// one: it releases zero bits.
#[derive(Clone, Copy, Debug)]
pub struct ReleaseFence<'a> {
    before: &'a Disclosure<'a>,
    after: &'a Disclosure<'a>,
}

impl<'a> ReleaseFence<'a> {
    /// A fence across a commit that may also have changed the audience's
    /// rights: `before` discloses the parent revision, `after` the commit.
    pub fn new(before: &'a Disclosure<'a>, after: &'a Disclosure<'a>) -> Self {
        Self { before, after }
    }

    /// A fence across a commit that left the audience's rights unchanged.
    pub fn with_unchanged_rights(disclosure: &'a Disclosure<'a>) -> Self {
        Self::new(disclosure, disclosure)
    }

    /// Whether `change` changed what the audience observes.
    pub fn discloses(&self, change: &RowChange<'_>) -> Result<bool, Error> {
        let before = match change.before {
            Some(values) => self
                .before
                .project_observed(change.row, change.shape, values)?,
            None => None,
        };
        let after = match change.after {
            Some(values) => self
                .after
                .project_observed(change.row, change.shape, values)?,
            None => None,
        };
        Ok(before != after)
    }

    /// The wake bit: whether any of `changes` changed what the audience
    /// observes.
    pub fn wakes(&self, changes: &[RowChange<'_>]) -> Result<bool, Error> {
        for change in changes {
            if self.discloses(change)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
