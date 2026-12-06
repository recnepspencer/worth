//! Query resolves owned correspondence against the publication selected by Native.
use super::*;
use crate::domain_computation::primary_graph::{
    root::application_publication::ApplicationPublication,
    schema_layout::WorthQueryPrimaryGraphLayout, WorthQueryApplicationOutputPosture,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use worth_relational::facade::{
    branch::AdmittedRelationalBranchBasis,
    identity::{EntityId, PartitionId},
    mvcc::{
        CompanionPreflightStop as Stop, RecordedRequiredOutputRole,
        RelationalRequiredOutputPublication, RequiredOutputPublicationMeaning,
        RequiredOutputRolePosture,
    },
    transactions::TransactionCommitError,
};

#[derive(Default)]
pub enum OutputPublicationSelection<'a> {
    #[default]
    Latest,
    Owned {
        publication: Option<RelationalRequiredOutputPublication>,
        layout: &'a WorthQueryPrimaryGraphLayout,
    },
}

impl WorthQueryApplicationOutputLineage {
    pub fn select_output_publication<'a>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        publisher: Option<&ApplicationPublication>,
        layout: &'a WorthQueryPrimaryGraphLayout,
        basis: &AdmittedRelationalBranchBasis,
        family: &str,
        scope: WorthQueryOperationScopeEntityBinding,
        partition: &[u8; 32],
    ) -> Result<OutputPublicationSelection<'a>, Stop> {
        if !self.owned_families.contains(family) {
            return Ok(OutputPublicationSelection::Latest);
        }
        let native = &publisher.ok_or(Stop::SelectedSourceMismatch)?.native;
        let scope = EntityId::new(
            PartitionId::new(scope.partition_id()),
            scope.local_slot(),
            scope.generation(),
        );
        let publication = native
            .owned_output_at(execution, basis, family, scope, partition)
            .map_err(native_stop)?;
        Ok(OutputPublicationSelection::Owned {
            publication,
            layout,
        })
    }
}

impl WorthQueryApplicationOutputLineage {
    pub(crate) fn select_owned_family<'a>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        publisher: Option<&ApplicationPublication>,
        layout: &'a WorthQueryPrimaryGraphLayout,
        basis: &AdmittedRelationalBranchBasis,
        family: &str,
        scope: WorthQueryOperationScopeEntityBinding,
    ) -> Result<Option<BTreeMap<[u8; 32], OutputPublicationSelection<'a>>>, Stop> {
        if !self.owned_families.contains(family) {
            return Ok(None);
        }
        let native = &publisher.ok_or(Stop::SelectedSourceMismatch)?.native;
        let scope = EntityId::new(
            PartitionId::new(scope.partition_id()),
            scope.local_slot(),
            scope.generation(),
        );
        let selected = native
            .owned_outputs_at(execution, basis, family, scope)
            .map_err(native_stop)?;
        Ok(Some(
            selected
                .into_iter()
                .map(|publication| {
                    (
                        *publication.meaning().source_partition.bytes(),
                        OutputPublicationSelection::Owned {
                            publication: Some(publication),
                            layout,
                        },
                    )
                })
                .collect(),
        ))
    }
}

impl OutputPublicationSelection<'_> {
    pub(crate) fn origin_commit(&self) -> Option<worth_relational::facade::history::CommitId> {
        match self {
            Self::Owned {
                publication: Some(publication),
                ..
            } => Some(publication.origin_commit()),
            _ => None,
        }
    }

    pub fn owned_source_epoch(&self) -> Option<[u8; 32]> {
        let Self::Owned {
            publication: Some(publication),
            ..
        } = self
        else {
            return None;
        };
        Some(*publication.meaning().source_epoch.bytes())
    }

    pub(crate) fn admits(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        row: &RecordedOutput,
    ) -> Result<bool, Stop> {
        match self {
            Self::Latest => Ok(true),
            Self::Owned {
                publication: None, ..
            } => Ok(false),
            Self::Owned {
                publication: Some(publication),
                ..
            } => {
                if let Some(original) = &row.required_publication {
                    return Ok(publication.same_origin(original));
                }
                let Some(checkpoint) = row
                    .native_prior_checkpoint
                    .as_ref()
                    .and_then(|prior| prior.recovered())
                else {
                    return Ok(false);
                };
                self.admits_checkpoint(execution, checkpoint)
            }
        }
    }

    pub fn admits_checkpoint(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        checkpoint: &crate::domain_computation::primary_graph::application_output_demand::WorthQueryAcceptedOutputCheckpointIdentity,
    ) -> Result<bool, Stop> {
        let Self::Owned {
            publication: Some(publication),
            layout,
        } = self
        else {
            return Ok(false);
        };
        let Some(dependency) = checkpoint.producer_dependency else {
            return Ok(false);
        };
        let selected = publication.meaning();
        if checkpoint.origin_commit != Some(publication.origin_commit())
            || checkpoint.source != *selected.source_epoch.bytes()
            || checkpoint.implementation != selected.implementation
            || checkpoint.producer.as_str() != publication.producer()
        {
            return Ok(false);
        }
        let meaning = RequiredOutputPublicationMeaning {
            implementation: checkpoint.implementation,
            family: selected.family.clone(),
            source_scope: EntityId::new(
                PartitionId::new(checkpoint.scope.partition_id()),
                checkpoint.scope.local_slot(),
                checkpoint.scope.generation(),
            ),
            source_partition: CanonicalDigestId::new(checkpoint.source_partition),
            source_epoch: CanonicalDigestId::new(checkpoint.source),
        };
        let roles = checkpoint
            .roles
            .iter()
            .map(|role| RecordedRequiredOutputRole {
                role: &role.role,
                entity_name: &role.entity_name,
                kind: layout
                    .entity_kind(&role.entity_name)
                    .expect("the installed checkpoint admitted the entity"),
                posture: match role.posture {
                    WorthQueryApplicationOutputPosture::Create => RequiredOutputRolePosture::Create,
                    WorthQueryApplicationOutputPosture::Preserve => {
                        RequiredOutputRolePosture::Preserve
                    }
                    WorthQueryApplicationOutputPosture::Retire => RequiredOutputRolePosture::Retire,
                },
                entity: Some(role.entity),
            });
        publication
            .matches_recorded_description(
                execution,
                &checkpoint.producer,
                &dependency,
                &meaning,
                roles,
            )
            .map_err(native_stop)
    }
}

pub(super) fn native_stop(error: TransactionCommitError) -> Stop {
    match error {
        TransactionCommitError::Execution { denial, .. } => {
            let worth_relational::facade::transactions::CommitExecutionDenialKind::Cause(cause) =
                denial.kind;
            Stop::Execution(cause)
        }
        _ => Stop::SelectedSourceMismatch,
    }
}
