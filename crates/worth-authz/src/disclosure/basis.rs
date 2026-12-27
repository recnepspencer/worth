//! The rows whose rights disclose a row. An ordinary row answers for
//! itself. A settled one shows only what the audience may read on every row
//! it was settled from, so one hidden witness makes it look never written.

use worth_id::{EntityId, ScopeKey};

use crate::facts::{effective_rights, Ability, Rights, RowRef, Witnessing};
use crate::rebac::Access;
use crate::Error;

/// What nobody holds on a settled row, whatever they hold on its witnesses:
/// writes are admitted separately on the subject or owned by a producer.
const UNHELD: Rights = Rights::BRANCH_LIFECYCLE.with(Ability::Write);

/// The rows one disclosure decision rests on.
pub(super) enum Basis {
    Own(RowRef),
    Every(Vec<Witness>),
}

/// One authored row behind a settled one, where the selected snapshot has it
/// and where the head has it now.
#[derive(Clone, Copy)]
pub(super) struct Witness {
    pub(super) entity: EntityId,
    pub(super) pinned: ScopeKey,
    current: ScopeKey,
}

impl Witness {
    /// A witness gone from the head is judged where it was last read.
    pub(super) fn at(
        entity: EntityId,
        pinned: ScopeKey,
        head: Option<&Access<'_>>,
    ) -> Result<Self, Error> {
        let current = match head {
            Some(head) => head.placement(entity)?.unwrap_or(pinned),
            None => pinned,
        };
        Ok(Self {
            entity,
            pinned,
            current,
        })
    }

    fn rights(self, selected: &Access<'_>, head: Option<&Access<'_>>) -> Result<Rights, Error> {
        let pinned = selected.rights_on_row(RowRef::new(self.entity, self.pinned))?;
        match head {
            Some(head) if !pinned.is_empty() => Ok(effective_rights(
                pinned,
                head.rights_on_row(RowRef::new(self.entity, self.current))?,
            )),
            _ => Ok(pinned),
        }
    }

    pub(super) fn allows(
        self,
        selected: &Access<'_>,
        head: Option<&Access<'_>>,
        needed: Rights,
    ) -> Result<bool, Error> {
        Ok(
            selected.allows(RowRef::new(self.entity, self.pinned), needed)?
                && match head {
                    Some(head) => head.allows(RowRef::new(self.entity, self.current), needed)?,
                    None => true,
                },
        )
    }
}

impl Basis {
    /// Reads the witnesses of `row` at the selected snapshot only: the head
    /// may have settled other rows since, or none.
    pub(super) fn of(
        row: RowRef,
        selected: &Access<'_>,
        head: Option<&Access<'_>>,
    ) -> Result<Self, Error> {
        let mut entities = Vec::new();
        if selected.witnesses(row, &mut entities)? == Witnessing::Own {
            return Ok(Self::Own(row));
        }
        let mut witnesses = Vec::with_capacity(entities.len());
        for entity in entities {
            // A settled row never outlives a witness, so a witness without
            // a placement discloses nothing rather than one row fewer.
            let Some(pinned) = selected.placement(entity)? else {
                return Ok(Self::Every(Vec::new()));
            };
            witnesses.push(Witness::at(entity, pinned, head)?);
        }
        Ok(Self::Every(witnesses))
    }

    pub(super) fn rights(
        &self,
        selected: &Access<'_>,
        head: Option<&Access<'_>>,
    ) -> Result<Rights, Error> {
        let witnesses = match self {
            Self::Own(row) => {
                let held = selected.rights_on_row(*row)?;
                return match head {
                    Some(head) => Ok(effective_rights(held, head.rights_on_row(*row)?)),
                    None => Ok(held),
                };
            }
            Self::Every(witnesses) => witnesses,
        };
        let mut shared: Option<Rights> = None;
        for witness in witnesses {
            let held = witness.rights(selected, head)?;
            let rights = shared.map_or(held, |shared| shared.intersect(held));
            if rights.is_empty() {
                return Ok(Rights::NONE);
            }
            shared = Some(rights);
        }
        Ok(shared.unwrap_or_default().without(UNHELD))
    }

    pub(super) fn allows(
        &self,
        selected: &Access<'_>,
        head: Option<&Access<'_>>,
        needed: Rights,
    ) -> Result<bool, Error> {
        let witnesses = match self {
            Self::Own(row) => {
                return Ok(selected.allows(*row, needed)?
                    && match head {
                        Some(head) => head.allows(*row, needed)?,
                        None => true,
                    })
            }
            Self::Every(witnesses) => witnesses,
        };
        if witnesses.is_empty() || !needed.intersect(UNHELD).is_empty() {
            return Ok(false);
        }
        for witness in witnesses {
            if !witness.allows(selected, head, needed)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
