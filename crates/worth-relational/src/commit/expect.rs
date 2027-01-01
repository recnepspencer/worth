//! Preconditions an action states about the head it read: an entity's newest stamp, or one
//! field's value. They are checked against the head as committed when the action began, in the
//! commit's first stage, as recorded reads, so a commit that moved them first refuses this one
//! at the fence; and they are bound into a keyed run's request digest.

use super::{tx::Tx, tx_stored::stored_cell};
use crate::{
    git::BranchHead,
    rows::{aspect_key, cell, directory_key, DirectoryRow, RowKey, Scope},
    Error,
};
use worth_id::{usize_to_u64, Derivation, Domain, EntityId, SchemaAspectId, Stamp};
use worth_value::{encode_column, Value};

/// A mismatch is final even if the caller discards the error or
/// subsequently supplies a matching token.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum HeadFence {
    Unset,
    /// This draft read an answer's line up to its own parent. It lands there
    /// or not at all, and running the action again reads the line again.
    Parent,
    Matched,
    Refused,
}

/// One stated precondition.
#[derive(Clone, Debug, PartialEq)]
pub enum Expectation {
    Stamp {
        entity: EntityId,
        stamp: Option<Stamp>,
    },
    Cell {
        entity: EntityId,
        aspect: SchemaAspectId,
        expected: Vec<Value>,
    },
}

impl Tx {
    pub fn add_expectations(&mut self, expected: &[Expectation]) {
        self.expectations.extend_from_slice(expected);
    }
    /// Pin publication to the head this transaction actually read. The opening reference is
    /// immutable, so repeating the same token is safe and no other token can replace it.
    pub fn expect_head(&mut self, expected: &BranchHead) -> Result<(), Error> {
        if self.head_fence == HeadFence::Refused
            || self.reference.token(self.base.home) != *expected
        {
            self.head_fence = HeadFence::Refused;
            return Err(Error::HeadMoved {
                branch: self.branch,
                heads: Some(Box::new((*expected, self.reference.token(self.base.home)))),
            });
        }
        self.fence_head();
        Ok(())
    }

    /// Keep the opening reference fixed after keyed or history admission.
    pub(crate) fn fence_head(&mut self) {
        if self.head_fence != HeadFence::Refused {
            self.head_fence = HeadFence::Matched;
        }
    }

    /// Bind this draft, but not the action that wrote it, to its parent.
    pub(crate) fn fence_parent(&mut self) {
        if self.head_fence == HeadFence::Unset {
            self.head_fence = HeadFence::Parent;
        }
    }

    /// A fenced draft never rebases onto a different head.
    pub fn head_fenced(&self) -> bool {
        self.head_fence == HeadFence::Parent || self.names_head()
    }

    /// Whether the caller chose the head this action lands on. Losing a race
    /// for it is final: a second run would land on a head nobody chose.
    pub fn names_head(&self) -> bool {
        matches!(self.head_fence, HeadFence::Matched | HeadFence::Refused)
            || self.governed.action.is_some()
    }
    /// Commits only if `entity`'s newest row the writer observes on the head this action read is
    /// stamped `stamp` (`None`: the entity does not exist or is hidden), as
    /// [`ReadView::stamp`](crate::ReadView::stamp) answers it.
    pub fn expect_stamp(&mut self, entity: EntityId, stamp: Option<Stamp>) -> &mut Self {
        self.expectations.push(Expectation::Stamp { entity, stamp });
        self
    }
    /// Commits only if `aspect` of `entity` on the head this action read holds exactly the cell
    /// `expected`: every field, an additive set's every member. An absent aspect holds the empty
    /// cell, as a cleared field does.
    pub fn expect_cell(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        expected: Vec<Value>,
    ) -> &mut Self {
        self.expectations.push(Expectation::Cell {
            entity,
            aspect,
            expected,
        });
        self
    }
    /// Checks every stated precondition against the head as committed.
    pub(super) fn check_expectations(&mut self) -> Result<(), Error> {
        if self.head_fence == HeadFence::Refused {
            return Err(Error::HeadMoved {
                branch: self.branch,
                heads: None,
            });
        }
        for expectation in self.expectations.clone() {
            let (entity, holds) = match expectation {
                Expectation::Stamp { entity, stamp } => (entity, self.stamp_of(entity)? == stamp),
                Expectation::Cell {
                    entity,
                    aspect,
                    expected,
                } => {
                    if self.schema.measured(aspect) {
                        return Err(Error::UnknownAspect(aspect));
                    }
                    let found = match self.committed_placement(entity)? {
                        Some(placement) => self
                            .rows
                            .get_committed(&aspect_key(placement, entity, aspect))?,
                        None => None,
                    };
                    // Compared as stored, so a spilled field is never read.
                    let expected = stored_cell(&self.schema, aspect, expected)?;
                    (
                        entity,
                        found.unwrap_or_else(|| cell(Vec::new())) == expected,
                    )
                }
            };
            if !holds {
                return Err(Error::ExpectationFailed { entity });
            }
        }
        Ok(())
    }
    pub(super) fn committed_placement(
        &mut self,
        entity: EntityId,
    ) -> Result<Option<DirectoryRow>, Error> {
        self.rows
            .get_committed(&directory_key(entity))?
            .map(|cell| DirectoryRow::decode(&cell))
            .transpose()
    }
    fn stamp_of(&mut self, entity: EntityId) -> Result<Option<Stamp>, Error> {
        let Some(placement) = self.committed_placement(entity)? else {
            return Ok(None);
        };
        let range = RowKey::entity_range(Scope::Branch, placement.cluster, entity);
        self.rows.note_range_read(&range)?;
        // The stamp the writer was shown: over the rows its audience
        // observes, as `ReadView::stamp` answers it.
        match self.authority.disclosure_audience() {
            Some(_) => self.view()?.stamp(entity),
            None => Ok(self.rows.base().range_stamp(&range)?.newest),
        }
    }
}

/// The digest of `expectations`, in order.
pub fn expectation_digest(expectations: &[Expectation]) -> Result<[u8; 32], Error> {
    let mut hash = Derivation::new(Domain::Expectation);
    for expectation in expectations {
        let (tag, fields) = match expectation {
            Expectation::Stamp { entity, stamp } => (
                0u8,
                vec![
                    Value::Entity(*entity),
                    stamp.map_or(Value::Bool(false), Value::Stamp),
                ],
            ),
            Expectation::Cell {
                entity,
                aspect,
                expected,
            } => {
                let mut fields = vec![
                    Value::Entity(*entity),
                    Value::UInt(u64::from(aspect.get())),
                    Value::UInt(usize_to_u64(expected.len())),
                ];
                fields.extend(expected.iter().cloned());
                (2u8, fields)
            }
        };
        hash = hash.fixed(&[tag]).fixed(encode_column(&fields)?.as_bytes());
    }
    Ok(hash.finish())
}
