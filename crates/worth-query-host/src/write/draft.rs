//! The draft one attempt of a declared action writes through: typed rows
//! written into one relational transaction as one principal. Every row
//! the writer names must be visible to it, judged through the
//! transaction's own read set; an invisible row and an absent row refuse
//! alike ([`Error::NotFound`]).

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::DisclosedOptional;
use worth_id::{EntityId, ScopeKey};
use worth_relational::{cluster_of, ReadView, Tx};
use worth_value::Value;

use super::{EditStage, WriteLog};
use crate::home::Core;
use crate::schema::{check_written, ClassSide, EntityLayout, RowState, Written};
use crate::Error;

/// One attempt of action `A`'s writes on program `P`'s rows. It writes
/// only what `A` declares: each write method is bounded by
/// [`Writes`](worth_query_decl::Writes), so an undeclared write does not
/// compile.
pub struct Draft<'a, P, A> {
    pub(super) tx: &'a mut Tx,
    pub(super) core: &'a Arc<Core>,
    pub(super) view: &'a ReadView,
    pub(super) scope: ScopeKey,
    pub(super) log: &'a mut WriteLog,
    program: PhantomData<fn() -> (P, A)>,
}

impl<'a, P, A> Draft<'a, P, A> {
    pub(crate) fn new(
        tx: &'a mut Tx,
        core: &'a Arc<Core>,
        view: &'a ReadView,
        log: &'a mut WriteLog,
    ) -> Self {
        Self {
            tx,
            core,
            view,
            scope: ScopeKey::new(0),
            log,
            program: PhantomData,
        }
    }

    /// The disclosure scope rows inserted from now on belong to.
    pub fn in_scope(&mut self, scope: ScopeKey) -> &mut Self {
        self.scope = scope;
        self
    }

    /// The summary the commit's account carries.
    pub fn summary(&mut self, summary: impl Into<String>) -> &mut Self {
        self.log.summary = Some(summary.into());
        self
    }

    /// Commits in undo group `group`: consecutive commits of one group
    /// undo and redo as one step.
    pub fn undo_group(&mut self, group: u64) -> &mut Self {
        self.tx.set_undo_group(group);
        self
    }

    /// Refuses `entity` unless this attempt created it or the writer may
    /// see it on the head the transaction began on; the check joins the
    /// transaction's read set, so the commit rebases onto a moved head
    /// only while the row stays visible there.
    pub(super) fn visible(&mut self, entity: EntityId) -> Result<(), Error> {
        match self.log.created.contains(&entity) || self.tx.visible(entity)? {
            true => Ok(()),
            false => Err(Error::NotFound(entity)),
        }
    }

    pub(super) fn field_stage(&mut self) -> EditStage<'_, P, A> {
        EditStage::new(
            self.tx.field_writes(),
            self.core,
            self.view,
            &self.log.created,
            &mut self.log.fields,
            None,
        )
    }

    pub(super) fn create(
        &mut self,
        layout: &EntityLayout,
        slots: Vec<Option<Value>>,
        parent: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let entity = match layout.class {
            None => (self.tx).create(layout.table, cluster_of(self.scope), self.scope)?,
            Some(ClassSide::Owner) => self.tx.create_owner(layout.table, self.scope)?,
            // The owner's partition is the row's: it is disclosed with it.
            Some(ClassSide::Child { via, .. }) => {
                let Some(Some(Value::Entity(owner))) = slots.get(via) else {
                    return Err(Error::unsupported(
                        layout.name,
                        "a row disclosed with an owner names it",
                    ));
                };
                self.visible(*owner)?;
                self.tx.create_child(layout.table, *owner)?
            }
        };
        self.born((layout, entity), slots, parent)
    }

    /// Stores every field of `entity`, which this attempt just placed.
    pub(super) fn born(
        &mut self,
        (layout, entity): (&EntityLayout, EntityId),
        slots: Vec<Option<Value>>,
        parent: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        self.log.created.insert(entity);
        let empty = vec![None; layout.fields.len()];
        self.field_stage().store(
            (layout, entity),
            (&empty, None),
            (&slots, parent),
            Written::All,
        )?;
        Ok(entity)
    }
}

impl<P, A> EditStage<'_, P, A> {
    /// Writes `entity` from the stored `before` row to `after`, naming the
    /// fields `written`: only the aspects whose value moved.
    pub(super) fn store(
        &mut self,
        (layout, entity): (&EntityLayout, EntityId),
        before: RowState<'_>,
        after: RowState<'_>,
        written: Written,
    ) -> Result<(), Error> {
        // A stored child row names its owner; creating one names it first.
        if let Some(ClassSide::Child { via, .. }) = layout.class
            && matches!(before.0.get(via), Some(Some(_)))
            && before.0.get(via) != after.0.get(via)
        {
            return Err(Error::unsupported(
                layout.name,
                "a row disclosed with an owner keeps the owner it was created under",
            ));
        }
        let (created, view, formulas) = (
            self.created.contains(&entity),
            self.view,
            &self.log.formulas,
        );
        // Whether the writer wrote `field` of the row in this attempt, or
        // may read it as the row began.
        let mut disclosed = |field: usize| -> Result<bool, Error> {
            Ok(created
                || formulas.contains(&(entity, field))
                || self
                    .prior
                    .is_some_and(|log| log.formulas.contains(&(entity, field)))
                || (view.fields(entity, &[layout.aspect_of(field)?])?)
                    .is_some_and(|(_, v)| !v.contains(&DisclosedOptional::Withheld)))
        };
        let attachment = if let Written::Attachment(index, staged) = written {
            Some((layout.aspect_of(index)?, staged))
        } else {
            for (index, slot) in after.0.iter().enumerate() {
                if written.contains(index)
                    && let Some(Value::Blob(blob)) = slot
                {
                    // Check disclosure first. Matching a withheld value must
                    // have exactly the same outcome as guessing it wrong.
                    let unchanged_slot = disclosed(index)? && before.0.get(index) == Some(slot);
                    if !unchanged_slot {
                        self.tx
                            .check_blob_field(entity, layout.aspect_of(index)?, **blob)?;
                    }
                }
            }
            None
        };
        check_written(
            &self.core.program,
            layout,
            (after.0, written),
            &mut disclosed,
        )?;
        let values = |slots: &[Option<Value>]| slots.iter().flatten().cloned().collect::<Vec<_>>();
        self.reference_homes(entity, &values(before.0), &values(after.0))?;
        for (aspect, cell) in layout.writes(before, after)? {
            if attachment.is_some_and(|(target, _)| target == aspect) {
                continue;
            }
            match cell {
                Some(cell) => self.tx.put(entity, aspect, cell)?,
                None if self.tx.get(entity, aspect)?.is_some() => self.tx.remove(entity, aspect)?,
                None => {}
            }
        }
        if let Some((aspect, staged)) = attachment {
            self.tx.bind_blob(entity, aspect, staged)?;
        }
        // Only a write that landed makes its formulas the writer's own.
        let formula = |field: &usize| {
            layout
                .fields
                .get(*field)
                .is_some_and(|f| f.formula().is_some())
        };
        let named = (0..layout.fields.len()).filter(|f| written.contains(*f) && formula(f));
        self.log.formulas.extend(named.map(|field| (entity, field)));
        self.log.wrote.insert((layout.name, written.slot()));
        Ok(())
    }

    pub(super) fn parent_of(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<Option<EntityId>, Error> {
        let Some(owner) = layout.owner else {
            return Ok(None);
        };
        Ok(match self.tx.get(entity, owner.aspect)?.as_deref() {
            Some([Value::Entity(parent)]) => Some(*parent),
            _ => None,
        })
    }

    /// Writes one slot of `entity`, keeping the others as stored.
    pub(super) fn set_slot(
        &mut self,
        layout: &EntityLayout,
        (entity, field): (EntityId, usize),
        value: Option<Value>,
    ) -> Result<(), Error> {
        if !self.created.contains(&entity) && !self.tx.visible(entity)? {
            return Err(Error::NotFound(entity));
        }
        self.write_slot(layout, (entity, field), value, Written::One(field))
    }

    pub(super) fn write_slot(
        &mut self,
        layout: &EntityLayout,
        (entity, field): (EntityId, usize),
        value: Option<Value>,
        written: Written,
    ) -> Result<(), Error> {
        let before = self.stored_slots(layout, entity)?;
        let mut after = before.clone();
        let Some(slot) = after.get_mut(field) else {
            return Err(Error::unsupported(
                layout.name,
                "a row has one slot per declared field",
            ));
        };
        *slot = value;
        let parent = self.parent_of(layout, entity)?;
        self.store(
            (layout, entity),
            (&before, parent),
            (&after, parent),
            written,
        )
    }

    pub(super) fn stored_slots(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<Vec<Option<Value>>, Error> {
        let tx = &mut self.tx;
        layout.slots(|aspect| Ok(tx.get(entity, aspect)?))
    }
}
