//! Preconditions an action states about the head it read: an entity's
//! newest stamp, or one field's value. They are checked against the head
//! as committed when the action began, in the commit's first stage, as
//! recorded reads, so a commit that moved them first refuses this one at
//! the fence; and they are bound into a keyed run's request digest.

use sha2::Digest;
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, Stamp};
use worth_value::{encode_column, Value};

use super::tx::Tx;
use crate::rows::{aspect_key, directory_key, DirectoryRow, RowKey, Scope};
use crate::Error;

/// One stated precondition.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expectation {
    Stamp {
        entity: EntityId,
        stamp: Option<Stamp>,
    },
    Field {
        entity: EntityId,
        aspect: SchemaAspectId,
        field: usize,
        expected: Option<Value>,
    },
}

impl Tx {
    /// Commits only if `entity`'s newest row the writer observes on the
    /// head this action read is stamped `stamp` (`None`: the entity does
    /// not exist or is hidden), as [`ReadView::stamp`](crate::ReadView::stamp)
    /// answers it.
    pub fn expect_stamp(&mut self, entity: EntityId, stamp: Option<Stamp>) -> &mut Self {
        self.expectations.push(Expectation::Stamp { entity, stamp });
        self
    }

    /// Commits only if field `field` of `aspect` of `entity` on the head
    /// this action read holds `expected` (`None`: absent).
    pub fn expect_field(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        field: usize,
        expected: Option<Value>,
    ) -> &mut Self {
        self.expectations.push(Expectation::Field {
            entity,
            aspect,
            field,
            expected,
        });
        self
    }

    /// Checks every stated precondition against the head as committed.
    pub(crate) fn check_expectations(&mut self) -> Result<(), Error> {
        for expectation in self.expectations.clone() {
            let (entity, holds) = match expectation {
                Expectation::Stamp { entity, stamp } => (entity, self.stamp_of(entity)? == stamp),
                Expectation::Field {
                    entity,
                    aspect,
                    field,
                    expected,
                } => {
                    let found = match self.committed_placement(entity)? {
                        Some(placement) => self
                            .rows
                            .get_committed(&aspect_key(placement, entity, aspect))?
                            .and_then(|fields| fields.get(field).cloned()),
                        None => None,
                    };
                    (entity, found == expected)
                }
            };
            if !holds {
                return Err(Error::ExpectationFailed { entity });
            }
        }
        Ok(())
    }

    fn committed_placement(&mut self, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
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
        match self.actor.or(self.observer) {
            Some(_) => self.view()?.stamp(entity),
            None => Ok(self.rows.base().range_stamp(&range)?.newest),
        }
    }
}

/// The digest of `expectations`, in order.
pub(crate) fn expectation_digest(expectations: &[Expectation]) -> Result<[u8; 32], Error> {
    let mut hash = crate::digest::tagged("worth.relational.expectations");
    for expectation in expectations {
        let (tag, fields) = match expectation {
            Expectation::Stamp { entity, stamp } => (
                0u8,
                vec![
                    Value::Entity(*entity),
                    stamp.map_or(Value::Bool(false), Value::Stamp),
                ],
            ),
            Expectation::Field {
                entity,
                aspect,
                field,
                expected,
            } => (
                1,
                vec![
                    Value::Entity(*entity),
                    Value::UInt(u64::from(aspect.get())),
                    Value::UInt(usize_to_u64(*field)),
                    expected.clone().unwrap_or(Value::Bool(false)),
                    Value::Bool(expected.is_some()),
                ],
            ),
        };
        hash.update([tag]);
        hash.update(encode_column(&fields)?.as_bytes());
    }
    Ok(hash.finalize().into())
}
