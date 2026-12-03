//! Home custody follows the actual affinity; native owners alone report release.
use crate::ports::{ManagedRunBranchLease, ManagedRunObligationPort};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
};
use worth_foundational::facade::ManagedRunObligationIdentity;
use worth_query_execution_obligations::facade::query_obligations::{
    QueryManagedRunPosture, QueryObligationDenial,
};

pub fn observe_managed_execution_release(
    release: &crate::domain_computation::WorthQueryProviderExecutionReleaseEvidence,
) -> worth_query_execution_obligations::facade::query_obligations::QueryManagedExecutionRelease {
    worth_query_execution_obligations::facade::query_obligations::QueryManagedExecutionRelease {
        disposal: release.disposal(),
        destructor: release.destructor(),
    }
}

pub fn observe_managed_run_resources(
    native_released: bool,
    work: &crate::domain_computation::WorthQueryManagedProviderWorkEvidence,
) -> worth_query_execution_obligations::facade::query_obligations::QueryManagedRunResources {
    let releases = work.provider_execution_release();
    let provider_execution = releases
        .recovery_evidence()
        .map(observe_managed_execution_release)
        .or_else(|| {
            (releases.release_count() != 0).then_some(
                worth_query_execution_obligations::facade::query_obligations::QueryManagedExecutionRelease {
                    disposal: crate::domain_computation::WorthQueryProviderExecutionDisposalDisposition::Completed,
                    destructor: crate::domain_computation::WorthQueryProviderExecutionDestructorDisposition::Completed,
                },
            )
        });
    worth_query_execution_obligations::facade::query_obligations::QueryManagedRunResources {
        native_released: native_released && work.provider_retained_bytes() == 0,
        checkpoint: None,
        provider_execution,
        restored_execution: None,
    }
}

#[derive(Default)]
pub struct ManagedRunCustodyRegistry {
    history: OnceLock<Arc<dyn ManagedRunObligationPort>>,
    live: Mutex<BTreeMap<String, Arc<ManagedRunCustody>>>,
}
pub struct ManagedRunIdentity {
    pub(super) logical: Arc<str>,
    pub(super) custody: Option<Arc<ManagedRunCustody>>,
}
struct EphemeralRun {
    branch: worth_runtime_world::facade::ProductBranchIncarnation,
    _lease: ManagedRunBranchLease,
}

pub struct ManagedRunCustody {
    identity: Mutex<Option<ManagedRunObligationIdentity>>,
    ephemeral: Mutex<Option<EphemeralRun>>,
    settlement: Mutex<()>,
    recovery: Mutex<Option<worth_query_execution_obligations::facade::query_obligations::QueryManagedRunRecovery>>,
    logical: Arc<str>,
    history: Arc<dyn ManagedRunObligationPort>,
    posture: Mutex<Option<(QueryManagedRunPosture, String)>>,
    original: Mutex<Option<worth_query_execution_obligations::facade::query_obligations::QueryManagedCleanupOriginal>>,
}
impl ManagedRunCustodyRegistry {
    pub fn bind(
        &self,
        history: Arc<dyn ManagedRunObligationPort>,
    ) -> Result<(), QueryObligationDenial> {
        if let Some(known) = self.history.get() {
            return if Arc::ptr_eq(known, &history) {
                Ok(())
            } else {
                Err(QueryObligationDenial::ForeignHome)
            };
        }
        self.history
            .set(history)
            .map_err(|_| QueryObligationDenial::PublicationPending)
    }
    pub fn issue(
        &self,
        attempt: &str,
        atomic: bool,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        product: Option<&worth_runtime_world::facade::ProductBranchObservation>,
    ) -> Result<(ManagedRunIdentity, Option<QueryObligationDenial>), QueryObligationDenial> {
        let Some(history) = self.history.get() else {
            return Ok((ManagedRunIdentity::local(), None));
        };
        let known = self
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(attempt)
            .cloned();
        let logical = if let Some(known) = known {
            let retained = match known.identity() {
                Some(identity) => known
                    .history
                    .settle_managed_run_retention(request, identity),
                None => Ok(known.has_ephemeral_lease()),
            };
            match retained {
                Ok(false) => {
                    self.remove(attempt, &known);
                    Arc::clone(&known.logical)
                }
                retained => {
                    return Ok((
                        ManagedRunIdentity {
                            logical: Arc::clone(&known.logical),
                            custody: Some(known),
                        },
                        retained.err(),
                    ));
                }
            }
        } else {
            super::run_affinity::fresh_logical_identity()
        };
        self.flush(request)?;
        let branch = product
            .map(worth_runtime_world::facade::ProductBranchObservation::lifecycle_incarnation);
        let (identity, ephemeral, pending) = if atomic {
            let Some(branch) = branch else {
                return Ok((
                    ManagedRunIdentity {
                        logical,
                        custody: None,
                    },
                    None,
                ));
            };
            let lease = history.lease_managed_run_branch(branch)?;
            (
                None,
                Some(EphemeralRun {
                    branch,
                    _lease: lease,
                }),
                None,
            )
        } else {
            let Some((identity, pending)) =
                history.retain_managed_run(request, &logical, attempt, branch)?
            else {
                return Ok((
                    ManagedRunIdentity {
                        logical,
                        custody: None,
                    },
                    None,
                ));
            };
            (Some(identity), None, pending)
        };
        let custody = Arc::new(ManagedRunCustody {
            identity: Mutex::new(identity),
            ephemeral: Mutex::new(ephemeral),
            settlement: Mutex::new(()),
            logical: Arc::clone(&logical),
            history: Arc::clone(history),
            posture: Mutex::new(None),
            original: Mutex::new(None),
            recovery: Mutex::new(None),
        });
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(attempt.to_owned(), Arc::clone(&custody));
        Ok((
            ManagedRunIdentity {
                logical,
                custody: Some(custody),
            },
            pending,
        ))
    }
    pub fn flush(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        let live = self
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|(attempt, owner)| (attempt.clone(), Arc::clone(owner)))
            .collect::<Vec<_>>();
        for (attempt, owner) in live {
            if owner.settle(request, &attempt)? {
                self.remove(&attempt, &owner);
            }
        }
        Ok(())
    }

    pub fn settle_run_after_cleanup(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        attempt: &str,
        owner: &Arc<ManagedRunCustody>,
    ) -> Result<(), QueryObligationDenial> {
        if (owner.has_ephemeral_lease() || owner.identity().is_some())
            && owner.settle(request, attempt)?
        {
            self.remove(attempt, owner);
        }
        Ok(())
    }

    fn remove(&self, attempt: &str, owner: &Arc<ManagedRunCustody>) {
        let mut live = self
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if live
            .get(attempt)
            .is_some_and(|current| Arc::ptr_eq(current, owner))
        {
            live.remove(attempt);
        }
    }
}

mod settlement;

impl ManagedRunIdentity {
    pub(super) fn local() -> Self {
        Self {
            logical: super::run_affinity::fresh_logical_identity(),
            custody: None,
        }
    }
}
impl ManagedRunCustody {
    pub(super) fn record_recovery(
        &self,
        cause: worth_query_execution_obligations::facade::query_obligations::QueryManagedRunRecovery,
    ) {
        self.recovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(cause);
    }
    pub fn associate_original(
        &self,
        original: Option<worth_query_execution_obligations::facade::query_obligations::QueryManagedCleanupOriginal>,
    ) {
        if let Some(original) = original {
            let mut known = self
                .original
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(known) = *known {
                assert_eq!(
                    known, original,
                    "the original managed work cannot change World subject"
                );
            }
            *known = Some(original);
        }
    }
    pub fn record_admission_release(&self, attempt: &str) {
        self.record(QueryManagedRunPosture::AdmissionReleased, attempt);
    }
    pub(super) fn record(&self, posture: QueryManagedRunPosture, attempt: &str) {
        if posture.completed_cleanly()
            && self
                .recovery
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_none()
        {
            self.release_ephemeral_lease();
        }
        *self
            .posture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((posture, attempt.to_owned()));
    }
}
