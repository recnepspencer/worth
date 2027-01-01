//! An ordered batch inside the enclosing action attempt.
use std::marker::PhantomData;

use worth_exec::{unbounded_budget, uncancellable_token, Work};
use worth_id::{EntityId, ScopeKey};
use worth_query_decl::lowering::{
    Declares, Entity, FieldRef, FieldType, ProgramScope, Reads, WorthEntity, WritableField,
    WritesField,
};
use worth_query_decl::EntityRef;
use worth_relational::{FieldReader, FieldWrites};

use super::reads::Fields;
use super::{Draft, FieldLog};
use crate::home::Core;
use crate::Error;

/// Read-only evaluation at a candidate prefix, under the action's opening authority.
pub struct EditView<'a, P, A> {
    pub(super) inner: EditViewCore<'a>,
    program: PhantomData<fn() -> (P, A)>,
}

pub(super) struct EditViewCore<'a> {
    pub(super) fields: Fields<'a>,
    work: &'a Work,
}

impl<P, A> EditView<'_, P, A> {
    /// The child request for nested calculations and charges.
    #[inline]
    pub fn work(&self) -> &Work {
        self.inner.work()
    }

    /// As [`Draft::read_field`], including absence, withholding and derived operands.
    #[inline]
    pub fn read_field<E: WorthEntity, T: FieldType, I>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Error>
    where
        P: Declares<Entity, E>,
        A: Reads<E>,
    {
        self.inner.fields.field::<E, T, I>(id, field)
    }
}

impl<'a> crate::write::EditViewCore<'a> {
    fn new(work: &'a Work, tx: FieldReader<'a>, core: &'a Core) -> Self {
        Self {
            fields: Fields { tx, core },
            work,
        }
    }

    pub(super) fn before(&mut self) -> Result<EditViewCore<'_>, Error> {
        Ok(EditViewCore::new(
            self.work,
            self.fields.tx.before()?,
            self.fields.core,
        ))
    }

    pub(super) fn work(&self) -> &Work {
        self.work
    }
}

/// Serial row, field and relation storage. No attachments, effects or changes
/// to the enclosing draft's scope, preconditions or transaction controls.
pub struct EditStage<'a, P, A> {
    pub(super) inner: EditStageCore<'a>,
    program: PhantomData<fn() -> (P, A)>,
}

pub(super) struct EditStageCore<'a> {
    pub(super) tx: FieldWrites<'a>,
    pub(super) core: &'a Core,
    pub(super) scope: ScopeKey,
    pub(super) log: &'a mut FieldLog,
    pub(super) prior: Option<&'a FieldLog>,
    pub(super) actor: EntityId,
    pub(super) active_action: Option<&'static str>,
}

impl<P, A> EditStage<'_, P, A> {
    /// Set exactly a field writable by the enclosing action.
    #[inline]
    pub fn set<E: WorthEntity + WritableField<I, A>, T: FieldType, I>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: WritesField<E, I>,
    {
        self.inner.set::<E, T, I>(id, field, value)
    }
}

impl<'a> crate::write::EditStageCore<'a> {
    pub(super) fn new(
        tx: FieldWrites<'a>,
        core: &'a Core,
        scope: ScopeKey,
        log: &'a mut FieldLog,
        prior: Option<&'a FieldLog>,
        (actor, active_action): (EntityId, Option<&'static str>),
    ) -> Self {
        Self {
            tx,
            core,
            scope,
            log,
            prior,
            actor,
            active_action,
        }
    }

    pub(super) fn set<E: WorthEntity, T: FieldType, I>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.set_slot(layout, (id.id(), field.index()), value.write_slot()?)
    }
}

// Ordinary actions have a home worker policy and no caller budget or token.
fn action_work(core: &Core) -> Work {
    core.lowered.confinement().track_work(
        core.engine_config()
            .worker_pool()
            .issue_root_work(unbounded_budget(), uncancellable_token()),
    )
}

struct Refused<E>(E);

impl<E: From<Error>> From<worth_exec::Error> for Refused<E> {
    fn from(error: worth_exec::Error) -> Self {
        Self(Error::from(error).into())
    }
}

impl<E: From<Error>> From<worth_relational::Error> for Refused<E> {
    fn from(error: worth_relational::Error) -> Self {
        Self(Error::from(error).into())
    }
}

impl<P: ProgramScope, A> Draft<'_, P, A> {
    /// Evaluate pure proposals on shared prefixes and stage in authored order.
    /// The evaluator may run more than once. Use only the supplied view and
    /// immutable inputs. Neither callback may perform external effects.
    /// A failure discards every staged write, retaining the observed reads
    /// for the ordinary action fence. Success does not itself publish.
    #[inline]
    pub fn edit_ordered<T: Sync, D: Send, E: From<Error> + Send>(
        &mut self,
        items: &[T],
        evaluate: impl Fn(&mut EditView<'_, P, A>, &T) -> Result<D, E> + Sync,
        mut stage: impl FnMut(&mut EditStage<'_, P, A>, D) -> Result<(), E>,
    ) -> Result<(), E> {
        self.inner.edit_ordered(
            items,
            &|inner, item| {
                evaluate(
                    &mut EditView {
                        inner,
                        program: PhantomData,
                    },
                    item,
                )
            },
            &mut |inner, delta| {
                stage(
                    &mut EditStage {
                        inner,
                        program: PhantomData,
                    },
                    delta,
                )
            },
        )
    }
}

impl super::DraftCore<'_> {
    fn edit_ordered<T: Sync, D: Send, E: From<Error> + Send>(
        &mut self,
        items: &[T],
        evaluate: &(dyn Fn(EditViewCore<'_>, &T) -> Result<D, E> + Sync),
        stage: &mut dyn FnMut(EditStageCore<'_>, D) -> Result<(), E>,
    ) -> Result<(), E> {
        if items.is_empty() {
            return Ok(());
        }
        let (core, scope, active) = (
            self.core,
            self.scope,
            (self.principal(), self.active_action),
        );
        let mut added = FieldLog {
            birth_order: self.log.fields.birth_order.as_ref().map(|_| Vec::new()),
            ..FieldLog::default()
        };
        let prior = &self.log.fields;
        self.tx
            .edit_fields(
                &action_work(core),
                items,
                |child, tx, item| {
                    let reader = EditViewCore::new(child, tx, core);
                    evaluate(reader, item).map_err(Refused)
                },
                |tx, delta| {
                    let fields =
                        EditStageCore::new(tx, core, scope, &mut added, Some(prior), active);
                    stage(fields, delta).map_err(Refused)
                },
            )
            .map_err(|Refused(error)| error)?;
        if let (Some(all), Some(ids)) = (&mut self.log.fields.birth_order, added.birth_order) {
            all.extend(ids);
        }
        self.log.fields.created.extend(added.created);
        self.log.fields.formulas.extend(added.formulas);
        self.log.fields.wrote.extend(added.wrote);
        Ok(())
    }
}
