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

use super::{record::HomeReferences, EditStageCore, WriteLog};
use crate::home::Core;
use crate::schema::{check_written, AspectWrite, ClassSide, EntityLayout, RowState, Written};
use crate::Error;

/// One attempt of action `A`'s writes on program `P`'s rows. It writes
/// only what `A` declares: each write method is bounded by
/// [`Writes`](worth_query_decl::Writes), so an undeclared write does not
/// compile.
pub struct Draft<'a, P, A> {
    pub(crate) inner: DraftCore<'a>,
    program: PhantomData<fn(P) -> (P, A)>,
}

pub(crate) struct DraftCore<'a> {
    pub(super) tx: &'a mut Tx,
    pub(super) core: &'a Arc<Core>,
    pub(super) view: &'a ReadView,
    pub(super) scope: ScopeKey,
    pub(super) log: &'a mut WriteLog,
}

impl<'a, P, A> Draft<'a, P, A> {
    #[inline]
    pub(crate) fn new(
        tx: &'a mut Tx,
        core: &'a Arc<Core>,
        view: &'a ReadView,
        log: &'a mut WriteLog,
    ) -> Self {
        Self {
            inner: DraftCore {
                tx,
                core,
                view,
                scope: ScopeKey::DEFAULT,
                log,
            },
            program: PhantomData,
        }
    }

    /// Narrow this action's settlement budget and observe cancellation
    /// through WAL admission. After admission the receipt is binding.
    pub fn limit_settlement(
        &mut self,
        budget: worth_exec::ExecutionBudget,
        stop: worth_exec::CancellationToken,
    ) {
        self.inner.tx.limit_settlement(budget, stop);
    }

    /// Reborrow the same transaction and write log with the original action's rights.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&mut self) -> Draft<'_, M, A>
    where
        P: worth_query_decl::Contains<M>,
    {
        self.reborrow()
    }

    /// Borrow this transaction through a composed write declaration.
    /// Only the outer action runs and owns admission and effects.
    #[inline]
    pub fn subaction<B: worth_query_decl::WorthAction>(&mut self) -> Draft<'_, P, B>
    where
        A: worth_query_decl::Composes<B>,
    {
        self.reborrow()
    }

    #[inline]
    fn reborrow<M, B>(&mut self) -> Draft<'_, M, B> {
        Draft {
            inner: DraftCore {
                tx: self.inner.tx,
                core: self.inner.core,
                view: self.inner.view,
                scope: self.inner.scope,
                log: self.inner.log,
            },
            program: PhantomData,
        }
    }

    /// The disclosure scope rows inserted from now on belong to.
    #[inline]
    pub fn in_scope(&mut self, scope: ScopeKey) -> &mut Self {
        self.inner.scope = scope;
        self
    }

    /// Every branch reader can see this summary, even when the changed
    /// rows are hidden. Keep private row contents out of it.
    #[inline]
    pub fn summary(&mut self, summary: impl Into<String>) -> &mut Self {
        self.inner.log.summary = Some(summary.into());
        self
    }

    /// Commits in undo group `group`: consecutive commits of one group
    /// undo and redo as one step.
    #[inline]
    pub fn undo_group(&mut self, group: u64) -> &mut Self {
        self.inner.tx.set_undo_group(group);
        self
    }
}

impl<'a> crate::write::DraftCore<'a> {
    /// Refuses `entity` unless this attempt created it or the writer may
    /// see it on the head the transaction began on or, in a signed merge,
    /// as the source brings it to a head without it; the check joins the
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

    pub(super) fn field_stage(&mut self) -> EditStageCore<'_> {
        EditStageCore::new(
            self.tx.field_writes(),
            self.core,
            self.scope,
            &mut self.log.fields,
            None,
        )
    }
}

impl crate::write::EditStageCore<'_> {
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
            Placement::Scoped
            | Placement::Owner
            | Placement::Child(_)
            | Placement::KeyedChild(_, _)
            | Placement::Witnessed(_, _)
            | Placement::Part(_, _)
            | Placement::ByKey(_) => None,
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
            Placement::KeyedChild(owner, key) => {
                self.tx.insert_class_child_keyed(layout.table, owner, key)?
            }
            Placement::Principal(id) => {
                self.tx.insert(id, self.scope)?;
                id
            }
            Placement::Witnessed(key, witnesses) => {
                self.tx
                    .insert_witnessed(layout.table, key, witnesses, None)?
            }
            Placement::Part(owner, key) => self.tx.insert_part(layout.table, owner, key)?,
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
    KeyedChild(EntityId, &'k [u8]),
    Principal(EntityId),
    Witnessed(&'k [u8], &'k [EntityId]),
    Part(EntityId, &'k [u8]),
    ByKey(&'k [u8]),
}

struct Prepared {
    written: Written,
    cells: Vec<AspectWrite>,
    references: HomeReferences,
    attachment: Option<(SchemaAspectId, StagedBlobId)>,
}

impl crate::write::EditStageCore<'_> {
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
        if self
            .core
            .program
            .entity(layout.name)
            .is_some_and(|e| e.answers().is_some())
        {
            return Err(Error::unsupported(
                layout.name,
                "only Draft::ask and Draft::answer write an answer",
            ));
        }
        // Whether the writer wrote `field` of the row in this attempt, or
        // may read it as the row began, decided through the transaction's
        // disclosure gate.
        let created = entity.is_some_and(|entity| self.created(entity));
        let EditStageCore {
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
        // A withheld link must give the same refusal for an empty field and
        // a hidden endpoint. Check the field before consulting either target.
        if let Some(source) = entity {
            for (index, field) in layout.fields.iter().enumerate() {
                if written.contains(index)
                    && field.linked_relation().is_some()
                    && !disclosed(tx, index)?
                {
                    return Err(Error::NotFound(source));
                }
            }
        }
        for (index, field) in layout.fields.iter().enumerate() {
            let Some((_, _, within)) = field.pick() else {
                continue;
            };
            if !written.contains(index) && !within.is_some_and(|slot| written.contains(slot)) {
                continue;
            }
            if entity.is_some() && !disclosed(tx, index)? {
                return Err(Error::unsupported(
                    layout.name,
                    "unavailable persistent pick",
                ));
            }
            let Some(Some(Value::Name(name))) = after.0.get(index) else {
                continue;
            };
            let via = within.or(match layout.class {
                Some(ClassSide::Child { via, .. }) => Some(via),
                _ => None,
            });
            let owner = match via {
                Some(slot) => match after.0.get(slot) {
                    Some(Some(Value::Entity(id))) => Some(*id),
                    _ => None,
                },
                None => entity,
            };
            let Some(owner) = owner else {
                return Err(Error::unsupported(layout.name, "missing pick owner"));
            };
            let scheme = core.lowered.pick_scheme(field)?;
            if !tx.admits_pick(**name, scheme, owner)? {
                return Err(Error::unsupported(
                    layout.name,
                    "unavailable persistent pick",
                ));
            }
        }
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
            if !disclosed(tx, field)? {
                return Ok(None);
            }
            let unread = match (after.0.get(field), entity) {
                (Some(None), Some(entity)) => {
                    let slot = layout.slot(field)?;
                    slot.value(&tx.get(entity, slot.aspect)?.unwrap_or_default())?
                }
                (stored, _) => stored.cloned().flatten(),
            };
            Ok(Some(match unread {
                Some(Value::Text(source)) => Some(source),
                _ => None,
            }))
        })?;
        for (index, field) in layout.fields.iter().enumerate() {
            if written.contains(index) && field.linked_relation().is_some() {
                for value in [before.0.get(index), after.0.get(index)] {
                    if let Some(Some(Value::Entity(target))) = value {
                        self.visible(*target)?;
                    }
                }
            }
        }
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
}
