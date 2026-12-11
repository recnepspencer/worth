//! Disclosure for one audience: rights at the selected snapshot, fenced by
//! the current head.

use worth_id::ScopeKey;
use worth_value::Value;

use super::{DisclosedRow, RowDisclosure, RowShape};
use crate::facts::{effective_rights, Rights, RowRef};
use crate::kernel::FieldAccess;
use crate::rebac::{Access, Audience, PartitionAccess};
use crate::Error;

/// Row and field disclosure for one audience.
///
/// A read pinned at an older snapshot uses only the rights it held there that
/// it still holds at the current head, so a revocation at the head hides rows
/// from every older read at once.
#[derive(Clone, Debug)]
pub struct Disclosure<'a> {
    selected: Access<'a>,
    head: Option<Access<'a>>,
}

impl<'a> Disclosure<'a> {
    /// Disclosure at a snapshot that is the current head.
    pub fn at_head(head: Access<'a>) -> Self {
        Self {
            selected: head,
            head: None,
        }
    }

    /// Disclosure at an older `selected` snapshot, fenced by the rights the
    /// same principal holds at `head`.
    pub fn fenced(selected: Access<'a>, head: Access<'a>) -> Result<Self, Error> {
        if selected.audience().principal() != head.audience().principal() {
            return Err(Error::AudienceMismatch {
                selected: selected.audience().principal(),
                head: head.audience().principal(),
            });
        }
        Ok(Self {
            selected,
            head: Some(head),
        })
    }

    pub fn audience(&self) -> Audience {
        self.selected.audience()
    }

    /// The rights that govern `row`: [`effective_rights`] of the selected
    /// snapshot and the head.
    pub fn rights(&self, row: RowRef) -> Result<Rights, Error> {
        let selected = self.selected.rights_on_row(row)?;
        match &self.head {
            Some(head) => Ok(effective_rights(selected, head.rights_on_row(row)?)),
            None => Ok(selected),
        }
    }

    /// Whether the audience may use every right in `needed` on `row`: held
    /// at the selected snapshot and still held at the head. Like
    /// [`Access::decide`], it stops at the first ancestors whose allows cover
    /// `needed` when no deny can reach the audience.
    pub fn allows(&self, row: RowRef, needed: Rights) -> Result<bool, Error> {
        if !self.selected.allows(row, needed)? {
            return Ok(false);
        }
        match &self.head {
            Some(head) => head.allows(row, needed),
            None => Ok(true),
        }
    }

    /// The disclosure of a row of `shape`.
    pub fn row(&self, row: RowRef, shape: &RowShape) -> Result<RowDisclosure, Error> {
        Ok(RowDisclosure::from_rights(self.rights(row)?, shape))
    }

    /// The row as the audience observes it, or `None` when it is hidden.
    pub fn project(
        &self,
        row: RowRef,
        shape: &RowShape,
        values: &[Value],
    ) -> Result<Option<DisclosedRow>, Error> {
        DisclosedRow::project(row, shape, &self.row(row, shape)?, values)
    }

    /// The row as the audience observes it for change detection: `None`
    /// when it is hidden, and when the audience observes none of its fields
    /// (each withheld, or a secret seen only as its summary), present or
    /// not, so a diff, a landing or a wake never tells whether such a row
    /// is set (S8). A row of no fields (an entity's presence) is observed
    /// wherever it is visible.
    pub fn project_observed(
        &self,
        row: RowRef,
        shape: &RowShape,
        values: &[Value],
    ) -> Result<Option<DisclosedRow>, Error> {
        let decided = self.row(row, shape)?;
        let observed = (0..shape.len()).any(|field| {
            matches!(
                decided.field_access(field),
                FieldAccess::Observed | FieldAccess::Revealable
            )
        });
        if !shape.is_empty() && !observed {
            return Ok(None);
        }
        DisclosedRow::project(row, shape, &decided, values)
    }

    /// How the rows of `scope` look when each needs `needs`, at both the
    /// selected snapshot and the head.
    pub fn partition_access(&self, scope: ScopeKey, needs: Rights) -> PartitionAccess {
        let selected = self.selected.partition_access(scope, needs);
        let head = self.head.as_ref().map_or(PartitionAccess::Whole, |head| {
            head.partition_access(scope, needs)
        });
        match (selected, head) {
            (PartitionAccess::Hidden, _) | (_, PartitionAccess::Hidden) => PartitionAccess::Hidden,
            (PartitionAccess::Whole, PartitionAccess::Whole) => PartitionAccess::Whole,
            _ => PartitionAccess::PerRow,
        }
    }
}
