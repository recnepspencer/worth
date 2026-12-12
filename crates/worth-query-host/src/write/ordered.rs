//! An ordered batch inside the enclosing action attempt.
use std::marker::PhantomData;

use worth_exec::{CancellationToken, ExecutionBudget, Work};
use worth_id::ScopeKey;
use worth_query_decl::{
    Declares, EntityRef, FieldRef, FieldType, WorthEntity, WritableField, WritesField,
};
use worth_relational::{FieldReader, FieldWrites, ReadView};

use super::reads::Fields;
use super::{Draft, FieldLog};
use crate::home::Core;
use crate::Error;

/// Read-only evaluation at a candidate prefix, under the action's opening authority.
pub struct EditView<'a, P, A> {
    pub(super) fields: Fields<'a>,
    work: &'a Work,
    program: PhantomData<fn() -> (P, A)>,
}

impl<'a, P, A> EditView<'a, P, A> {
    fn new(work: &'a Work, tx: FieldReader<'a>, core: &'a Core) -> Self {
        Self {
            fields: Fields { tx, core },
            work,
            program: PhantomData,
        }
    }

    pub(super) fn before(&mut self) -> Result<EditView<'_, P, A>, Error> {
        Ok(EditView::new(
            self.work,
            self.fields.tx.before()?,
            self.fields.core,
        ))
    }

    /// The child request for nested calculations and charges.
    pub fn work(&self) -> &Work {
        self.work
    }

    /// As [`Draft::field`], including absence, withholding and derived operands.
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<T>, Error>
    where
        P: Declares<E>,
    {
        self.fields.field(id, field)
    }
}

/// Serial row, field and relation storage. No attachments, effects or changes
/// to the enclosing draft's scope, preconditions or transaction controls.
pub struct EditStage<'a, P, A> {
    pub(super) tx: FieldWrites<'a>,
    pub(super) core: &'a Core,
    pub(super) view: &'a ReadView,
    pub(super) scope: ScopeKey,
    pub(super) log: &'a mut FieldLog,
    pub(super) prior: Option<&'a FieldLog>,
    program: PhantomData<fn() -> (P, A)>,
}

impl<'a, P, A> EditStage<'a, P, A> {
    pub(super) fn new(
        tx: FieldWrites<'a>,
        core: &'a Core,
        view: &'a ReadView,
        scope: ScopeKey,
        log: &'a mut FieldLog,
        prior: Option<&'a FieldLog>,
    ) -> Self {
        Self {
            tx,
            core,
            view,
            scope,
            log,
            prior,
            program: PhantomData,
        }
    }

    /// Set exactly a field writable by the enclosing action.
    pub fn set<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<E>,
        A: WritesField<E, I>,
    {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.set_slot(layout, (id.id(), field.index()), value.write_slot()?)
    }
}

// Ordinary actions have a home worker policy and no caller budget or token.
fn action_work(core: &Core) -> Work {
    Work::new(
        core.config.workers,
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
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

impl<P, A> Draft<'_, P, A> {
    /// Evaluate pure proposals on shared prefixes and stage in authored order.
    /// The evaluator may run more than once. Use only the supplied view and
    /// immutable inputs. Neither callback may perform external effects.
    /// A failure discards every staged write, retaining the observed reads
    /// for the ordinary action fence. Success does not itself publish.
    pub fn edit_ordered<T: Sync, D: Send, E: From<Error> + Send>(
        &mut self,
        items: &[T],
        evaluate: impl Fn(&mut EditView<'_, P, A>, &T) -> Result<D, E> + Sync,
        mut stage: impl FnMut(&mut EditStage<'_, P, A>, D) -> Result<(), E>,
    ) -> Result<(), E> {
        if items.is_empty() {
            return Ok(());
        }
        let (core, view, scope) = (self.core, self.view, self.scope);
        let mut added = FieldLog::default();
        let prior = &self.log.fields;
        self.tx
            .edit_fields(
                &action_work(core),
                items,
                |child, tx, item| {
                    let mut reader = EditView::new(child, tx, core);
                    evaluate(&mut reader, item).map_err(Refused)
                },
                |tx, delta| {
                    let mut fields = EditStage::new(tx, core, view, scope, &mut added, Some(prior));
                    stage(&mut fields, delta).map_err(Refused)
                },
            )
            .map_err(|Refused(error)| error)?;
        self.log.fields.created.extend(added.created);
        self.log.fields.formulas.extend(added.formulas);
        self.log.fields.wrote.extend(added.wrote);
        Ok(())
    }
}
