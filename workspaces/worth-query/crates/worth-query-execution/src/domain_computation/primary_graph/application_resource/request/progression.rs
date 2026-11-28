//! Advancement returns opaque custody; it does not implicitly disclose state.
use super::super::{
    action, selector::WorthQueryApplicationResource, stop::WorthQueryResourceActionDenial,
    storage::ResourceStorage,
};
use super::*;
use worth_query_installation::facade::WorthQueryResourceAccessPurpose as Purpose;

/// The installed runtime's response to an explicit revalidation request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryResourceRevalidation {
    Coalesced,
    Denied,
    Replaced,
}

impl<Schema: ApplicationSchema> WorthQueryApplicationResourcesRequest<'_, '_, '_, Schema> {
    pub fn advance<Binding: ApplicationResourceBinding<Schema>>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
    ) -> Result<(), WorthQueryResourceActionDenial> {
        self.progress(handle, |_, _, _| Ok(None), advance_resource)
    }

    pub fn advance_governed<Binding, Capability, Operation, Input>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
        capability: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
    ) -> Result<(), WorthQueryResourceActionDenial>
    where
        Binding: ApplicationResourceBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = AccessScope<Schema, Binding>>,
    {
        self.progress(
            handle,
            |installed, principal, scope| self.pending(installed, principal, scope, capability),
            advance_resource,
        )
    }

    /// Uses the existing Native freshness/revalidation owner. Original input,
    /// parameters and original business Product remain the same association.
    pub fn revalidate<Binding: ApplicationResourceBinding<Schema>>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
    ) -> Result<(), WorthQueryResourceActionDenial> {
        self.revalidate_with_outcome(handle).map(drop)
    }

    pub fn revalidate_with_outcome<Binding: ApplicationResourceBinding<Schema>>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
    ) -> Result<WorthQueryResourceRevalidation, WorthQueryResourceActionDenial> {
        self.progress(
            handle,
            |_, _, _| Ok(None),
            super::super::progression::revalidate,
        )
    }

    pub fn revalidate_governed<Binding, Capability, Operation, Input>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
        capability: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
    ) -> Result<(), WorthQueryResourceActionDenial>
    where
        Binding: ApplicationResourceBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = AccessScope<Schema, Binding>>,
    {
        self.revalidate_governed_with_outcome(handle, capability)
            .map(drop)
    }

    pub fn revalidate_governed_with_outcome<Binding, Capability, Operation, Input>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
        capability: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
    ) -> Result<WorthQueryResourceRevalidation, WorthQueryResourceActionDenial>
    where
        Binding: ApplicationResourceBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = AccessScope<Schema, Binding>>,
    {
        self.progress(
            handle,
            |installed, principal, scope| self.pending(installed, principal, scope, capability),
            super::super::progression::revalidate,
        )
    }

    fn progress<Binding: ApplicationResourceBinding<Schema>, T>(
        &self,
        handle: &mut WorthQueryApplicationResource<Schema, Binding>,
        pending: impl FnOnce(
            &InstalledResourceBinding<Schema, Binding>,
            EntityId,
            EntityId,
        ) -> Result<
            Option<WorthQueryPendingApplicationQueryGovernance>,
            ResourceCause,
        >,
        advance: impl FnOnce(
            &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            &worth_execution::ExecutionRequest<'_, '_>,
            &InstalledResourceBinding<Schema, Binding>,
            &mut super::super::storage::ResourceRowLease,
            &crate::basis::WorthQueryProductBranchLease,
        ) -> Result<T, ResourceCause>,
    ) -> Result<T, WorthQueryResourceActionDenial> {
        self.open(|execution| {
            let installed = self.installed::<Binding>()?;
            action::with_existing(
                self.runtime,
                execution,
                self.external,
                self.request,
                &installed,
                handle.selector(),
                Purpose::Advance,
                |principal, scope| pending(&installed, principal, scope),
                ResourceStorage::take,
                |row, selected| advance(self.runtime, execution, &installed, row, selected),
                |row, outcome| {
                    drop(row);
                    Ok(outcome)
                },
            )
        })
        .map_err(Self::denial)
    }
}

fn advance_resource<Schema: ApplicationSchema, Binding: ApplicationResourceBinding<Schema>>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    installed: &InstalledResourceBinding<Schema, Binding>,
    row: &mut super::super::storage::ResourceRowLease,
    selected: &crate::basis::WorthQueryProductBranchLease,
) -> Result<(), ResourceCause> {
    super::super::progression::advance(runtime, execution, installed, row, selected, None)
}
