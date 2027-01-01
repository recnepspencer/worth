//! The draft one attempt of a declared action writes through: typed rows
//! written into one relational transaction as one principal. Every row
//! the writer names must be visible to it, judged through the
//! transaction's own read set; an invisible row and an absent row refuse
//! alike ([`Error::NotFound`]).

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::GrantTarget;
use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_query_decl::lowering::{Action, Composes, Declares, ProgramScope, ProjectResources};
use worth_relational::{FieldWrites, ReadView, StagedBlobId, Tx};
use worth_value::Value;

use super::{record::HomeReferences, EditStageCore, InstalledAction, PreparedAction, WriteLog};
use crate::home::Core;
use crate::Error;
use worth_query_settle::{check_written, AspectWrite, EntityLayout, RowState, Written};

/// One attempt of action `A`'s writes on program `P`'s rows. It writes
/// only what `A` declares: each write method is bounded by
/// [`Writes`](worth_query_decl::lowering::Writes), so an undeclared write does not
/// compile.
pub struct Draft<'a, P: ProgramScope, A> {
    pub(crate) inner: DraftCore<'a>,
    resources: P::Resources,
    program: PhantomData<fn(P) -> (P, A)>,
}

pub(crate) struct DraftCore<'a> {
    pub(super) tx: &'a mut Tx,
    pub(super) core: &'a Arc<Core>,
    pub(super) view: &'a ReadView,
    pub(super) scope: ScopeKey,
    pub(super) log: &'a mut WriteLog,
    pub(super) active_action: Option<&'static str>,
}

impl<'a, P: ProgramScope, A> Draft<'a, P, A> {
    #[inline]
    pub(crate) fn new(
        tx: &'a mut Tx,
        core: &'a Arc<Core>,
        view: &'a ReadView,
        log: &'a mut WriteLog,
        active_action: Option<&'static str>,
        resources: P::Resources,
    ) -> Self {
        Self {
            inner: DraftCore {
                tx,
                core,
                view,
                scope: ScopeKey::DEFAULT,
                log,
                active_action,
            },
            resources,
            program: PhantomData,
        }
    }

    pub(crate) fn limit_settlement_inner(
        &mut self,
        budget: worth_exec::ExecutionBudget,
        stop: worth_exec::CancellationToken,
    ) {
        self.inner.tx.limit_settlement(budget, stop);
    }

    /// Ask and dispatch in one attempt. Even a caught supplier failure
    /// invalidates this write, including any partially staged answer.
    pub fn ask<Q: super::SuppliedQuestion<P, A>>(
        &mut self,
        input: Q::Request,
    ) -> Result<Q::Receipt, Q::Refusal> {
        let resources = self.resources.clone();
        let result = Q::request(self, &resources, input);
        if result.is_err() {
            self.inner.log.poisoned = true;
        }
        result
    }
    /// Use short shared borrows of this attempt in a transaction handler.
    pub fn transaction(&mut self) -> super::Tx<'_, P, A> {
        super::Tx(std::cell::RefCell::new(
            self.reborrow(self.resources.clone()),
        ))
    }

    /// Reborrow the same transaction and write log with the original action's rights.
    #[inline]
    pub fn part<M>(&mut self) -> Draft<'_, M, A>
    where
        P: worth_query_decl::lowering::Contains<M>,
        M: worth_query_decl::lowering::WorthPart + ProjectResources<P>,
    {
        self.reborrow(M::project_resources(&self.resources))
    }

    fn reborrow<M: ProgramScope>(&mut self, resources: M::Resources) -> Draft<'_, M, A> {
        Draft {
            inner: DraftCore {
                tx: self.inner.tx,
                core: self.inner.core,
                view: self.inner.view,
                scope: self.inner.scope,
                log: self.inner.log,
                active_action: self.inner.active_action,
            },
            resources,
            program: PhantomData,
        }
    }

    /// Execute composed subaction `B`'s installed handler inside the same
    /// transaction. Resets `in_scope` to [`ScopeKey::DEFAULT`] on entry,
    /// checks `B`'s `requires` ability on `B`'s subject inside the transaction,
    /// refuses quorum, fresh-auth and once-per children, and credits
    /// `written_by` slot writes to `B`. Any refusal poisons the transaction.
    /// For a prepared child use [`Self::subaction_prepared`].
    pub fn subaction<B: InstalledAction<P>>(&mut self, input: B) -> Result<B::Made, B::Refusal>
    where
        P: Declares<Action, B>,
        A: Composes<B>,
    {
        self.apply_subaction_with(input, B::apply)
    }

    /// Like [`Self::subaction`], with a derived value for the child handler.
    /// The parent owns preparation and replay. A quorum or fresh-auth action
    /// cannot supply prepared values, even through an ordinary subaction.
    pub fn subaction_prepared<B: PreparedAction<P>>(
        &mut self,
        input: B,
        prepared: &B::Prepared,
    ) -> Result<B::Made, B::Refusal>
    where
        P: Declares<Action, B>,
        A: Composes<B>,
    {
        if !self.inner.log.preparation_allowed {
            self.inner.log.poisoned = true;
            return Err(Error::unsupported(
                A::ACTION.name(),
                "quorum and fresh_auth cannot authorize prepared values",
            )
            .into());
        }
        self.apply_subaction_with(input, |draft, input, resources| {
            B::apply_prepared(draft, input, prepared, resources)
        })
    }

    fn apply_subaction_with<B: InstalledAction<P>>(
        &mut self,
        input: B,
        apply: impl FnOnce(&mut Draft<'_, P, B>, B, &P::Resources) -> Result<B::Made, B::Refusal>,
    ) -> Result<B::Made, B::Refusal>
    where
        P: Declares<Action, B>,
        A: Composes<B>,
    {
        let (output, requirement) = self
            .apply_subaction(input, ScopeKey::DEFAULT, apply)
            .inspect_err(|_| self.inner.log.poisoned = true)?;
        if let Some((ability, subject)) = requirement {
            self.inner.tx.require(ability, subject);
        }
        Ok(output)
    }

    pub(super) fn apply_subaction<B: InstalledAction<P>>(
        &mut self,
        input: B,
        scope: ScopeKey,
        apply: impl FnOnce(&mut Draft<'_, P, B>, B, &P::Resources) -> Result<B::Made, B::Refusal>,
    ) -> Result<(B::Made, super::batch::Requirement), B::Refusal>
    where
        P: Declares<Action, B>,
    {
        let decl = B::ACTION;
        if decl.declares_once_per() || input.once_per()?.is_some() {
            return Err(
                Error::unsupported(decl.name(), "once_per requires session.act(input)").into(),
            );
        }
        let actor = self.inner.view.audience().principal();
        let subject: EntityId = input.subject(actor).into();
        let bits = |id: EntityId| u128::from_le_bytes(id.to_le_bytes());
        let Some(bound) = worth_query_runtime::admit_subaction(
            decl.approval_rule().is_some(),
            decl.fresh_auth_policy().is_some(),
            self.inner.tx.frame_subject().map(bits),
            bits(subject),
        ) else {
            return Err(Error::unsupported(
                decl.name(),
                "actions with quorum or fresh_auth cannot be composed as subactions",
            )
            .into());
        };
        let subject = EntityId::from_le_bytes(bound.to_le_bytes());
        if let Some(ability) = decl.required_ability() {
            let permitted = self
                .inner
                .tx
                .permits(ability, subject)
                .map_err(Error::from)?;
            if !permitted {
                return Err(Error::from(worth_authz::Error::MissingRight {
                    principal: actor,
                    ability,
                    target: GrantTarget::Entity(subject),
                })
                .into());
            }
        }
        if decl.is_external() && !self.inner.log.effects_admitted {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UndeclaredEffect,
            )
            .into());
        }
        let resources = self.resources.clone();
        let result = self.inner.tx.in_subaction(subject, |tx| {
            let mut sub = Draft {
                inner: DraftCore {
                    tx,
                    core: self.inner.core,
                    view: self.inner.view,
                    scope,
                    log: self.inner.log,
                    active_action: Some(decl.name()),
                },
                resources: resources.clone(),
                program: PhantomData,
            };
            apply(&mut sub, input, &resources)
        });
        result.map(|output| {
            (
                output,
                decl.required_ability().map(|ability| (ability, subject)),
            )
        })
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

    #[inline]
    pub(crate) fn undo_group_inner(&mut self, group: u64) {
        self.inner.tx.set_undo_group(group);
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
            false => Err(Error::not_found_entity(entity)),
        }
    }

    pub(super) fn field_stage(&mut self) -> EditStageCore<'_> {
        EditStageCore::new(
            self.tx.field_writes(),
            self.core,
            self.scope,
            &mut self.log.fields,
            None,
            (self.view.audience().principal(), self.active_action),
        )
    }
}

impl crate::write::EditStageCore<'_> {
    pub(super) fn created(&self, entity: EntityId) -> bool {
        self.log.created.contains(&entity)
            || self
                .prior
                .is_some_and(|prior| prior.created.contains(&entity))
    }

    pub(super) fn visible(&mut self, entity: EntityId) -> Result<(), Error> {
        if self.created(entity) || self.tx.visible(entity)? {
            Ok(())
        } else {
            Err(Error::not_found_entity(entity))
        }
    }

    pub(super) fn create(
        &mut self,
        layout: &EntityLayout,
        slots: Vec<Option<Value>>,
        parent: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let placement = match layout.class_parent() {
            None if layout.owns_class() => Placement::Owner,
            None => Placement::Scoped,
            // The owner's partition is the row's: it is disclosed with it.
            Some((via, _)) => {
                let Some(Some(Value::Entity(owner))) = slots.get(via) else {
                    return Err(Error::unsupported(
                        layout.name(),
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
        let is_transition = self.active_action.is_none();
        let mut guarded_births = Vec::new();
        for (index, field) in layout.fields().iter().enumerate() {
            let writers = field.written_by_actions();
            let has_writers = !writers.is_empty();
            let has_initial = field.has_initial();
            if !has_writers && !has_initial {
                continue;
            }
            let writer_authorized = self
                .active_action
                .is_some_and(|name| writers.contains(&name));
            let matches_initial = if field.initializes_actor() {
                let exact = matches!(slots.get(index), Some(Some(Value::Entity(id))) if worth_query_runtime::binds_actor(u128::from_le_bytes(self.actor.to_le_bytes()),u128::from_le_bytes(id.to_le_bytes())));
                if !exact {
                    return Err(Error::from(crate::WriteViolation {
                        action: self.active_action.unwrap_or("transition"),
                        entity: layout.name(),
                        field: Some(field.name()),
                        verb: crate::EditVerb::Insert,
                        reason: if has_initial {
                            crate::WriteReason::InitialMismatch
                        } else {
                            crate::WriteReason::Guarded
                        },
                    }));
                }
                exact
            } else if has_initial {
                let expected = field.initial_value()?.flatten();
                let actual = slots.get(index).cloned().flatten();
                actual == expected
            } else {
                false
            };
            if !worth_query_runtime::admit_slot_write(
                is_transition,
                has_writers,
                writer_authorized,
                has_initial,
                true,
                matches_initial,
            ) {
                return Err(Error::from(crate::WriteViolation {
                    action: self.active_action.unwrap_or("transition"),
                    entity: layout.name(),
                    field: Some(field.name()),
                    verb: crate::EditVerb::Insert,
                    reason: if has_initial {
                        crate::WriteReason::InitialMismatch
                    } else {
                        crate::WriteReason::Guarded
                    },
                }));
            }
            guarded_births.push((index, matches_initial));
        }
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
        let empty = vec![None; layout.fields().len()];
        let prepared = self.prepare(
            (layout, known),
            (&empty, None),
            (&slots, parent),
            (Written::ALL, &[]),
        )?;
        let entity = match placement {
            Placement::Scoped => self.tx.create(layout.table(), self.scope)?,
            Placement::Owner => self.tx.create_owner(layout.table(), self.scope)?,
            Placement::Child(owner) => self.tx.create_child(layout.table(), owner)?,
            Placement::KeyedChild(owner, key) => {
                self.tx.insert_child(layout.table(), owner, key)?
            }
            Placement::Principal(id) => {
                self.tx.insert(id, self.scope)?;
                id
            }
            Placement::Witnessed(key, witnesses) => {
                self.tx
                    .insert_witnessed(layout.table(), key, witnesses, None)?
            }
            Placement::Part(owner, key) => self.tx.insert_part(layout.table(), owner, key)?,
            Placement::ByKey(key) => self.tx.insert_keyed(layout.table(), self.scope, key)?,
        };
        self.apply(layout, entity, prepared, true)?;
        for (index, matches_initial) in guarded_births {
            self.log.wrote.insert(super::SlotWrite {
                verb: worth_query_decl::lowering::EditVerb::Insert,
                row: layout.name(),
                slot: Some(index),
                writer: self.active_action,
                born: true,
                matches_initial,
            });
        }
        self.log.born(entity);
        Ok(entity)
    }
}

mod placement;
pub(super) use placement::Placement;
