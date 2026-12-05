//! Installed Source-scoped rules use Native's complete invocation closure.
use super::{CustomInvariantExecutionContext, CustomInvariantScopePlanner};
use crate::contracts::{
    derived_relation::definition::DerivedRelationDenial, identity::data::record_ids::EntityId,
};
use crate::validation::candidate_source::{
    ManagedIndexSourcePreparationDenial as Denial, ManagedIndexSourceProgram,
    ManagedIndexSourceRead, PreparedManagedIndexSourceRead, SourceViews,
};

/// Set only by the installed Native scheduler; entity identity alone is not an audience.
#[derive(Clone)]
pub(super) struct ManagedSourceInvocation {
    pub(super) scope: Option<EntityId>,
    pub(super) sources: std::sync::Arc<[ManagedIndexSourceProgram]>,
}

fn read_source<'a>(
    invocation: Option<&ManagedSourceInvocation>,
    prepared: &'a PreparedManagedIndexSourceRead,
    views: SourceViews<'a>,
) -> Result<ManagedIndexSourceRead<'a>, Denial> {
    let invocation = invocation.ok_or(DerivedRelationDenial::OutsideDeclaredAccess)?;
    prepared.require_invocation(invocation.scope, &invocation.sources)?;
    crate::validation::candidate_source::read_observed_root(
        prepared,
        views,
        invocation.scope.is_some(),
    )
}

impl CustomInvariantScopePlanner<'_> {
    /// Retain only a declared program for this Native invocation.
    pub fn prepare_managed_index_source(
        &self,
        program: &ManagedIndexSourceProgram,
        scope: Option<EntityId>,
    ) -> Result<PreparedManagedIndexSourceRead, Denial> {
        let invocation = self
            .managed_scope
            .as_ref()
            .filter(|scope| scope.sources.contains(program))
            .ok_or(DerivedRelationDenial::OutsideDeclaredAccess)?;
        let selected = match (invocation.scope, scope) {
            (Some(scope), None) | (None, Some(scope)) => scope,
            _ => return Err(DerivedRelationDenial::OutsideDeclaredAccess.into()),
        };
        crate::validation::candidate_source::prepare_observed_root(
            program,
            selected,
            invocation.scope.is_some(),
            &invocation.sources,
            &self.committed_relations(),
            &self.relations(),
        )
    }

    #[cfg_attr(not(doctest), doc = include_str!("../../../docs/facade_examples/custom_invariant_managed_source.md"))]
    pub fn consume_managed_index_source<R>(
        &self,
        prepared: &PreparedManagedIndexSourceRead,
        consume: impl for<'loan> FnOnce(
            ManagedIndexSourceRead<'loan>,
            worth_execution::ExecutionRequest<'loan, 'loan>,
        ) -> R,
    ) -> Result<R, Denial> {
        let source = read_source(
            self.managed_scope.as_ref(),
            prepared,
            SourceViews {
                before: self.committed_relations(),
                after: self.relations(),
                before_fields: self.committed_aspect_states(),
                after_fields: self.aspect_states(),
            },
        )?;
        Ok(consume(source, self.read_budget().execution()))
    }

    /// Lend this invocation's exact Source delta (committed when `before`).
    pub fn lend_managed_index_source_changes<R>(
        &self,
        prepared: &PreparedManagedIndexSourceRead,
        before: bool,
        lend: impl FnOnce(&[EntityId]) -> R,
    ) -> Result<R, Denial> {
        self.consume_managed_index_source(prepared, |source, _| {
            source.changed_members(before).map(lend)
        })?
    }
    /// Observe the receiving invocation's own scope.
    pub fn observed_managed_index_scope(
        &self,
        prepared: &PreparedManagedIndexSourceRead,
    ) -> Result<EntityId, Denial> {
        let invoked = self.managed_scope.as_ref().and_then(|scope| scope.scope);
        let invoked = invoked.ok_or(DerivedRelationDenial::OutsideDeclaredAccess)?;
        self.consume_managed_index_source(prepared, |_, _| invoked)
    }
}

impl<'runtime> CustomInvariantExecutionContext<'runtime> {
    /// The prepared object carries no read grant. Reborrow checks this actual
    /// observation, receiving audience and original request before returning data.
    pub fn read_managed_index_source<'a>(
        &'a self,
        prepared: &'a PreparedManagedIndexSourceRead,
    ) -> Result<ManagedIndexSourceRead<'a>, Denial> {
        let invocation = self
            .managed_scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        read_source(
            invocation.as_ref(),
            prepared,
            SourceViews {
                before: self.committed_relations(),
                after: self.relations(),
                before_fields: self.committed_aspect_states(),
                after_fields: self.aspect_states(),
            },
        )
    }

    pub(super) fn in_managed_source_invocation<T>(
        &self,
        invocation: ManagedSourceInvocation,
        run: impl FnOnce(&Self) -> T,
    ) -> T {
        let previous = self
            .managed_scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(invocation);
        let _restore = InvocationRestore {
            context: self,
            previous,
        };
        run(self)
    }
}

struct InvocationRestore<'a, 'runtime> {
    context: &'a CustomInvariantExecutionContext<'runtime>,
    previous: Option<ManagedSourceInvocation>,
}

impl Drop for InvocationRestore<'_, '_> {
    fn drop(&mut self) {
        *self
            .context
            .managed_scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = self.previous.take();
    }
}
