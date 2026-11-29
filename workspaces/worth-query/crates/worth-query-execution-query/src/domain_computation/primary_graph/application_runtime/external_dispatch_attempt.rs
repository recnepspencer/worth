//! Runtime-owned admission for one physical post-commit dispatch attempt.

use std::sync::Arc;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::application_aftermath::external_effect::WorthQueryAdmittedExternalDispatchAttempt;
use crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord;
use crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation;

pub use worth_query_execution_lineage::facade::primary_graph::application_runtime::WorthQueryExternalDispatchAdmissionDenial;

/// The one terminal effect owner refused a new physical attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryTerminalEffectRefusal {
    AlreadyCompleted,
    TerminalIndexUnavailable,
}

impl From<WorthQueryTerminalEffectRefusal> for WorthQueryExternalDispatchAdmissionDenial {
    fn from(refusal: WorthQueryTerminalEffectRefusal) -> Self {
        match refusal {
            WorthQueryTerminalEffectRefusal::AlreadyCompleted => Self::AlreadyCompleted,
            WorthQueryTerminalEffectRefusal::TerminalIndexUnavailable => {
                Self::TerminalIndexUnavailable
            }
        }
    }
}

/// Opaque, move-only ordinal minted only while the runtime admits an attempt.
pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_runtime::external_dispatch_attempt_ordinal::WorthQueryExternalDispatchAttemptOrdinal;

/// Validated source, before journal custody has admitted a physical attempt.
pub struct WorthQueryPreparedExternalDispatchAttempt {
    committed: WorthQueryCommittedDispatchOutboxObservation,
    query_runtime: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
    ordinal: Option<WorthQueryExternalDispatchAttemptOrdinal>,
    clock: Arc<crate::domain_computation::runtime_time::WorthQueryRuntimeClock>,
}
impl WorthQueryPreparedExternalDispatchAttempt {
    pub fn admit_memory(
        self,
    ) -> Result<
        WorthQueryAdmittedExternalDispatchAttempt<'static>,
        WorthQueryExternalDispatchAdmissionDenial,
    > {
        let ordinal = self
            .ordinal
            .ok_or(WorthQueryExternalDispatchAdmissionDenial::DurableAttemptRecordRequired)?;
        Ok(WorthQueryAdmittedExternalDispatchAttempt::seal_memory(
            self.committed,
            self.query_runtime,
            ordinal,
            self.clock,
        ))
    }
    pub fn admit_recorded<'contact>(
        self,
        contact: &'contact crate::domain_computation::primary_graph::application_attempt::provider_execution::external_dispatch::durable_attempt::DurableDispatchContact<'contact>,
    ) -> Result<
        WorthQueryAdmittedExternalDispatchAttempt<'contact>,
        WorthQueryExternalDispatchAdmissionDenial,
    > {
        if self.ordinal.is_some()
            || Some(contact.recorded_attempt().home())
                != self
                    .committed
                    .committed_product_publication()
                    .product_branch()
                    .owner_identity()
                    .durable()
                    .map(|owner| owner.home())
        {
            return Err(WorthQueryExternalDispatchAdmissionDenial::ForeignProductWorld);
        }
        if contact.correlation() != self.committed.record().correlation().digest() {
            return Err(WorthQueryExternalDispatchAdmissionDenial::PublicationCommitMismatch);
        }
        Ok(WorthQueryAdmittedExternalDispatchAttempt::seal_recorded(
            self.committed,
            self.query_runtime,
            contact,
            self.clock,
        ))
    }
}

impl<Schema: worth_query_installation::facade::ApplicationSchema>
    WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    pub fn admit_external_dispatch_attempt(
        &self,
        committed: WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<WorthQueryPreparedExternalDispatchAttempt, WorthQueryExternalDispatchAdmissionDenial>
    {
        self.runtime
            .primary_provider
            .observe_external_dispatch_admission();
        let relational_runtime = self
            .runtime
            .product_runtime
            .source()
            .authoritative_source_profile()
            .runtime_instance_id();
        if committed.relational_runtime_instance_id() != relational_runtime {
            return Err(WorthQueryExternalDispatchAdmissionDenial::ForeignRelationalRuntime);
        }
        if committed
            .committed_product_publication()
            .product_branch()
            .owner_identity()
            != self.runtime.product_runtime.owner_ref().owner_identity()
        {
            return Err(WorthQueryExternalDispatchAdmissionDenial::ForeignProductWorld);
        }
        if committed.commit_reference()
            != committed
                .committed_product_publication()
                .relational_commit()
        {
            return Err(WorthQueryExternalDispatchAdmissionDenial::PublicationCommitMismatch);
        }
        // Installed inbound completion needs the original operation's exact
        // co-committed slot. A restored legacy row without it cannot enter the
        // physical rail and leave a completion that owner maintenance cannot find.
        if committed.record().inbound().is_some() && committed.record().operation_slot().is_none() {
            return Err(WorthQueryExternalDispatchAdmissionDenial::MissingInboundOperationSlot);
        }
        if committed.record().inbound().is_some()
            && self.has_retained_installed_transport_completion(committed.record().correlation())
        {
            return Err(WorthQueryExternalDispatchAdmissionDenial::CompletedTransportRetained);
        }
        self.refuse_completed_external_effect(committed.record())?;
        let ordinal = if self
            .runtime
            .product_runtime
            .owner_ref()
            .owner_identity()
            .durable()
            .is_some()
        {
            None
        } else {
            let ordinal = WorthQueryExternalDispatchAttemptOrdinal::mint(
                {
                    let update_counter = &self.runtime.next_external_dispatch_attempt;
                    let mut current = update_counter.load(std::sync::atomic::Ordering::Acquire);
                    loop {
                        let Some(updated_value) = current.checked_add(1) else {
                            break Err(current);
                        };
                        match update_counter.compare_exchange_weak(
                            current,
                            updated_value,
                            std::sync::atomic::Ordering::AcqRel,
                            std::sync::atomic::Ordering::Acquire,
                        ) {
                            Ok(previous) => break Ok(previous),
                            Err(reloaded_value) => current = reloaded_value,
                        }
                    }
                }
                .map_err(|_| WorthQueryExternalDispatchAdmissionDenial::AttemptIdentityExhausted)?,
            );
            Some(ordinal)
        };
        Ok(WorthQueryPreparedExternalDispatchAttempt {
            committed,
            query_runtime: self.runtime.authority_identity(),
            ordinal,
            clock: Arc::clone(&self.runtime.authorization_clock),
        })
    }

    /// Ask the one terminal effect owner before any physical attempt.
    ///
    /// Once World has performed the terminal transition, no new physical
    /// attempt may be admitted for this original effect. An attempt admitted
    /// before that transition may already be on the wire; the installed rail
    /// idempotency contract resolves that race. The committed outbox row may
    /// already be released, so this reads only the terminal owner.
    pub fn refuse_completed_external_effect(
        &self,
        record: &WorthQueryDispatchOutboxRecord,
    ) -> Result<(), WorthQueryTerminalEffectRefusal> {
        if self
            .runtime
            .inbound_custody
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .terminal_by_correlation(record.correlation())
            .is_some()
        {
            return Err(WorthQueryTerminalEffectRefusal::AlreadyCompleted);
        }
        if record.inbound().is_none() {
            return Ok(());
        }
        match self
            .runtime
            .primary_provider
            .lookup_completed_inbound(record.correlation())
        {
            Ok(Some(_)) => Err(WorthQueryTerminalEffectRefusal::AlreadyCompleted),
            Ok(None) => Ok(()),
            Err(_) => Err(WorthQueryTerminalEffectRefusal::TerminalIndexUnavailable),
        }
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema: worth_query_installation::facade::ApplicationSchema>
        WorthQueryPrimaryGraphApplicationRuntime<Schema>
    {
        #[doc(hidden)]
        pub fn admit_external_dispatch_attempt_for_test(
            &self,
            committed: WorthQueryCommittedDispatchOutboxObservation,
        ) -> Result<
            WorthQueryAdmittedExternalDispatchAttempt<'static>,
            WorthQueryExternalDispatchAdmissionDenial,
        > {
            Self::admit_external_dispatch_attempt(self, committed)?.admit_memory()
        }
    }
}
