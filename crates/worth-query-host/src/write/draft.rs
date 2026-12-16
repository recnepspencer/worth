//! The draft one attempt of a declared action writes through: typed rows
//! written into one relational transaction as one principal. Every row
//! the writer names must be visible to it, judged through the
//! transaction's own read set; an invisible row and an absent row refuse
//! alike ([`Error::NotFound`]).

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_relational::{FieldWrites, ReadView, StagedBlobId, Tx};
use worth_value::Value;

use super::{record::HomeReferences, EditStage, WriteLog};
use crate::home::Core;
use crate::schema::{check_written, AspectWrite, ClassSide, EntityLayout, RowState, Written};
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

    /// Every branch reader can see this summary, even when the changed
    /// rows are hidden. Keep private row contents out of it.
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
    /// transaction's read set through its disclosure gate, so the commit
    /// rebases onto a moved head only while the row stays visible there,
    /// and refuses when the writer's grant lapses before it seals.
    pub(super) fn visible(&mut self, entity: EntityId) -> Result<(), Error> {
        match self.log.fields.created.contains(&entity)
            || self.tx.field_reader()?.visible(entity)?
        {
            true => Ok(()),
            false => Err(Error::NotFound(entity)),
        }
    }

    pub(super) fn field_stage(&mut self) -> EditStage<'_, P, A> {
        EditStage::new(
            self.tx.field_writes(),
            self.core,
            self.scope,
            &mut self.log.fields,
            None,
        )
    }
}

impl<P, A> EditStage<'_, P, A> {
    fn created(&self, entity: EntityId) -> bool {
        self.log.created.contains(&entity)
            || self
                .prior
                .is_some_and(|prior| prior.created.contains(&entity))
    }

    pub(super) fn visible(&mut self, entity: EntityId) -> Result<(), Error> {
        if self.created(entity) || self.tx.visible(entity)? {
            Ok(())
        } else {
            Err(Error::NotFound(entity))
        }
    }

    pub(super) fn create(
        &mut self,
        layout: &EntityLayout,
        slots: Vec<Option<Value>>,
        parent: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let placement = match layout.class {
            None => Placement::Scoped,
            Some(ClassSide::Owner) => Placement::Owner,
            // The owner's partition is the row's: it is disclosed with it.
            Some(ClassSide::Child { via, .. }) => {
                let Some(Some(Value::Entity(owner))) = slots.get(via) else {
                    return Err(Error::unsupported(
                        layout.name,
                        "a row disclosed with an owner names it",
                    ));
                };
                self.visible(*owner)?;
                Placement::Child(*owner)
            }
        };
        self.born(layout, slots, parent, placement)
    }

    /// Prepare all fields before writing even the directory entry. Keeping a
    /// snapshot through each insertion would copy the growing draft on write.
    pub(super) fn born(
        &mut self,
        layout: &EntityLayout,
        slots: Vec<Option<Value>>,
        parent: Option<EntityId>,
        placement: Placement<'_>,
    ) -> Result<EntityId, Error> {
        // A keyed row is judged as the new row it is, never against one
        // its key may name already: that one may be hidden.
        let known = match placement {
            Placement::Principal(id) => Some(id),
            Placement::Scoped | Placement::Owner | Placement::Child(_) | Placement::ByKey(_) => {
                None
            }
        };
        let empty = vec![None; layout.fields.len()];
        let prepared = self.prepare(
            (layout, known),
            (&empty, None),
            (&slots, parent),
            (Written::All, &[]),
        )?;
        let entity = match placement {
            Placement::Scoped => self.tx.create(layout.table, self.scope)?,
            Placement::Owner => self.tx.create_owner(layout.table, self.scope)?,
            Placement::Child(owner) => self.tx.create_child(layout.table, owner)?,
            Placement::Principal(id) => {
                self.tx.insert(id, self.scope)?;
                id
            }
            Placement::ByKey(key) => self.tx.insert_keyed(layout.table, self.scope, key)?,
        };
        self.apply(layout, entity, prepared)?;
        self.log.created.insert(entity);
        Ok(entity)
    }
}

pub(super) enum Placement<'k> {
    Scoped,
    Owner,
    Child(EntityId),
    Principal(EntityId),
    ByKey(&'k [u8]),
}

struct Prepared {
    written: Written,
    cells: Vec<AspectWrite>,
    references: HomeReferences,
    attachment: Option<(SchemaAspectId, StagedBlobId)>,
}

impl<P, A> EditStage<'_, P, A> {
    /// Writes `entity` from the stored `before` row to `after`, naming the
    /// fields `written`: only the aspects whose value moved. A written `cold`
    /// field, left unread, is compared as stored, never by its bytes.
    pub(super) fn store(
        &mut self,
        (layout, entity): (&EntityLayout, EntityId),
        (before, cold): (RowState<'_>, &[usize]),
        after: RowState<'_>,
        written: Written,
    ) -> Result<(), Error> {
        let mut kept = std::borrow::Cow::Borrowed(before.0);
        let mut moved = Vec::new();
        for &index in cold.iter().filter(|index| written.contains(**index)) {
            let slot = layout.slot(index)?;
            let value = after.0.get(index).cloned().flatten();
            let cell = value.as_ref().map(|v| slot.cell(v));
            let cell = cell.transpose()?.unwrap_or_default();
            if self.tx.holds(entity, slot.aspect, cell)? {
                if let Some(kept) = kept.to_mut().get_mut(index) {
                    *kept = value;
                }
            } else {
                moved.push(index);
            }
        }
        let before = (&kept[..], before.1);
        let prepared = self.prepare((layout, Some(entity)), before, after, (written, &moved))?;
        self.apply(layout, entity, prepared)
    }

    fn prepare(
        &mut self,
        (layout, entity): (&EntityLayout, Option<EntityId>),
        before: RowState<'_>,
        after: RowState<'_>,
        (written, moved): (Written, &[usize]),
    ) -> Result<Prepared, Error> {
        self.core.lowered.schema.require_authored(layout.table)?;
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
        // Whether the writer wrote `field` of the row in this attempt, or
        // may read it as the row began, decided through the transaction's
        // disclosure gate.
        let created = entity.is_some_and(|entity| self.created(entity));
        let EditStage {
            tx,
            core,
            log,
            prior,
            ..
        } = self;
        let disclosed = |tx: &mut FieldWrites<'_>, field: usize| -> Result<bool, Error> {
            let Some(entity) = entity else {
                return Ok(true);
            };
            Ok(created
                || log.formulas.contains(&(entity, field))
                || prior.is_some_and(|log| log.formulas.contains(&(entity, field)))
                || (tx.disclosed_aspects(entity, &[layout.aspect_of(field)?])?)
                    .is_some_and(|allowed| allowed.iter().all(|&seen| seen)))
        };
        let attachment = if let Written::Attachment(index, staged) = written {
            Some((layout.aspect_of(index)?, staged))
        } else {
            for (index, slot) in after.0.iter().enumerate() {
                if written.contains(index)
                    && let Some(blob) = slot.as_ref().and_then(Value::held_blob)
                {
                    // Check disclosure first. Matching a withheld value must
                    // have exactly the same outcome as guessing it wrong.
                    let unchanged_slot = disclosed(tx, index)? && before.0.get(index) == Some(slot);
                    if !unchanged_slot {
                        tx.check_blob_field(entity, layout.aspect_of(index)?, *blob)?;
                    }
                }
            }
            None
        };
        check_written(&core.program, layout, (after.0, written), &mut |field| {
            disclosed(tx, field)
        })?;
        Ok(Prepared {
            written,
            attachment,
            references: self.prepare_references(before.0, after.0)?,
            cells: layout.writes(before, after, moved)?,
        })
    }

    fn apply(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
        Prepared {
            written,
            attachment,
            references,
            cells,
        }: Prepared,
    ) -> Result<(), Error> {
        self.reference_homes(entity, references)?;
        for (aspect, cell) in cells {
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
        self.visible(entity)?;
        self.write_slot(layout, (entity, field), value, Written::One(field))
    }

    pub(super) fn write_slot(
        &mut self,
        layout: &EntityLayout,
        (entity, field): (EntityId, usize),
        value: Option<Value>,
        written: Written,
    ) -> Result<(), Error> {
        let (before, cold) = self.stored_slots(layout, entity)?;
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
            ((&before, parent), &cold),
            (&after, parent),
            written,
        )
    }

    /// The stored slots of `entity`, and the fields left unread: a spilled
    /// one not in memory is `None`, so no write beside it reads its blob,
    /// refused or not. A formula field is read: its sources are.
    pub(super) fn stored_slots(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
    ) -> Result<(Vec<Option<Value>>, Vec<usize>), Error> {
        let (tx, mut cold) = (&mut self.tx, Vec::new());
        let mut slots = layout.slots(|aspect| {
            let formula = layout.field_of(aspect).and_then(|f| layout.fields.get(f));
            if formula.is_none_or(|field| field.formula().is_none()) && tx.cold(entity, aspect)? {
                cold.extend(layout.field_of(aspect));
                return Ok(None);
            }
            Ok(tx.get(entity, aspect)?)
        })?;
        for &index in &cold {
            if let Some(slot) = slots.get_mut(index) {
                *slot = None;
            }
        }
        Ok((slots, cold))
    }
}
