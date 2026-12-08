//! Route an admitted live observation to the Signal owner for the selected branch.
use std::time::Duration;

use worth_foundational::facade::{EntityId, PartitionId};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    observed::{ObservedValue, WorthObservedChannel},
    ApplicationSchema,
};
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_runtime::facade::execution_runtime::product_world::{
    ObservedIngestReceipt, WorthQueryObservedRuntimeDenial, WorthQueryObservedSignalWatch,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::{
    phase_custody::execution_request_for, WorthQueryAdvancementPhase,
};
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::authorization::eligibility::{
    WorthQueryAbilityEligibilityDenial as EligibilityDenial, WorthQueryEligibilityQuestion,
};

pub enum WorthQueryObservedCall<T> {
    Publish(T),
    Read,
    NextWake,
    /// Inspect the wake as an admission-clock deadline.
    NextDeadline,
    Watch,
}

pub enum WorthQueryObservedOutcome<T> {
    Published(ObservedIngestReceipt),
    Read(ObservedValue<T>),
    NextWake(Option<Duration>),
    /// The scheduled expiry on the clock that owns the observation.
    NextDeadline(Option<worth_execution::MonotonicDeadline>),
    Watch(WorthQueryObservedSignalWatch),
}

#[derive(Debug)]
pub enum ObservedDenial {
    ChannelNotInstalled,
    PermissionDenied,
    ObservedCapacityExceeded,
    Authorization(Box<EligibilityDenial>),
    Execution(Box<WorthQueryAdvancementDenial>),
    Signal(Box<WorthQueryObservedRuntimeDenial>),
}

worth_query_admission::query_denial_report!(
    ObservedDenial, "query.observed", "The observed channel request was refused.",
    match {
        Self::ChannelNotInstalled => (NotFound),
        Self::PermissionDenied => (Authorization),
        Self::ObservedCapacityExceeded => (Exhausted),
        Self::Authorization(cause) => (from cause.as_ref()),
        Self::Execution(cause) => (from cause.as_ref()),
        Self::Signal(_) => (Unavailable),
    }
);

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn observed_call<C: WorthObservedChannel<Schema>>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        key: C::Key,
        call: WorthQueryObservedCall<C::Value>,
    ) -> Result<WorthQueryObservedOutcome<C::Value>, ObservedDenial> {
        let channel = self
            .mutation_projection
            .readings()
            .and_then(|readings| readings.observed_channel::<Schema, C>())
            .ok_or(ObservedDenial::ChannelNotInstalled)?;
        let question = WorthQueryEligibilityQuestion::new(
            C::context(),
            C::publish_ability(),
            C::key_field(),
            key,
        );
        let selection = self
            .admit_observed_subject(phase, branch, asker, request, &question)
            .map_err(|cause| match cause {
                EligibilityDenial::Asker(_) | EligibilityDenial::Scope(_) => {
                    ObservedDenial::PermissionDenied
                }
                cause => ObservedDenial::Authorization(Box::new(cause)),
            })?
            .ok_or(ObservedDenial::PermissionDenied)?;
        let (selected, key) = selection;
        let key = EntityId::new(
            PartitionId::new(key.partition_value()),
            key.local_slot_value(),
            key.generation_value(),
        );
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            let foreign = WorthQueryOperationAuthorizationDenial::foreign_phase(
                question.ability().ability(),
                cause,
            );
            ObservedDenial::Authorization(Box::new(EligibilityDenial::Authorization(foreign)))
        })?;
        let branch = selected.observation();
        let result = match call {
            WorthQueryObservedCall::Publish(value) => self
                .product_runtime
                .publish_observed(&execution, branch, channel, key, value)
                .map(WorthQueryObservedOutcome::Published),
            WorthQueryObservedCall::Read => self
                .product_runtime
                .capture_observed(&execution, branch, channel, key)
                .and_then(|sample| {
                    sample
                        .copy_value()
                        .ok_or(WorthQueryObservedRuntimeDenial::PayloadTypeMismatch)
                })
                .map(WorthQueryObservedOutcome::Read),
            WorthQueryObservedCall::NextWake => self
                .product_runtime
                .next_observed_wake(branch, channel, key)
                .map(WorthQueryObservedOutcome::NextWake),
            WorthQueryObservedCall::NextDeadline => self
                .product_runtime
                .next_observed_deadline(branch, channel, key)
                .map(WorthQueryObservedOutcome::NextDeadline),
            WorthQueryObservedCall::Watch => self
                .product_runtime
                .watch_observed(branch, channel, key)
                .map(WorthQueryObservedOutcome::Watch),
        };
        result.map_err(|cause| match cause {
            WorthQueryObservedRuntimeDenial::ObservedCapacityExceeded => {
                ObservedDenial::ObservedCapacityExceeded
            }
            cause => ObservedDenial::Signal(Box::new(cause)),
        })
    }
}
