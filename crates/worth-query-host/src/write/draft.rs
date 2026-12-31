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
        A: worth_query_decl::lowering::Composes<B>,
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

mod storage;
