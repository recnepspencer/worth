//! One admitted schema graph is shared by source roles and selected roots.
use crate::durability::checkpoints::region_directory::corrupt;
use crate::durability::data::RecoveryPlan;
use crate::durability::source_initial_inputs::schema_catalog::ReadmittedSourceSchemaCatalog;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use contracts::schema::data::RelationalSchemaRegistryFieldsPort as _;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::root::schema::RelationalBranchRootSchemaAuthority;
use worth_relational_branch::internal_port::branch::transition::positioned::PositionedBranchTransitionOwnerPort as _;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeOwnerPort as _;
use worth_relational_contracts::internal_port as contracts;

#[derive(Debug, Clone)]
pub struct OriginalSchemaGraph {
    pub(crate) original:
        Arc<crate::durability::source_initial_inputs::source_admission::SourceOriginalInputs>,
    pub(crate) schemas: Arc<ReadmittedSourceSchemaCatalog>,
}
impl OriginalSchemaGraph {
    /// Keep the exact target of each Native navigation admitted by the
    /// selected Complete checkpoint's chronology.
    pub fn restore_navigation_history(
        &self,
        history: &mut worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), RelationalRecoveryStop> {
        use contracts::history::data::coordinates::CommitId;
        use worth_relational_branch::internal_port::branch::transition::record::RelationalBranchTransition;

        if let Some(covered) = &self.original.normalized {
            for record in &covered.transitions {
                request
                    .consult()
                    .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?;
                if let RelationalBranchTransition::Navigate { branch, head, .. } =
                    &record.transition
                {
                    history
                        .record_readmitted_navigation(branch, CommitId(head.selected_commit_id()));
                }
            }
        }
        Ok(())
    }

    pub fn admit(
        plan: &mut RecoveryPlan,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<Self>, RelationalRecoveryStop> {
        let mut graph = Self::admit_unbound(plan, request)?;
        if let Some(graph) = &mut graph {
            graph.bind_home_executables(
                plan.config.schema.registry.owner_content_formats(),
                request,
            )?;
            graph.bind_directories(plan, request)?;
        }
        Ok(graph)
    }

    pub(crate) fn admit_unbound(
        plan: &RecoveryPlan,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<Self>, RelationalRecoveryStop> {
        let Some(original) = &plan.original_source else {
            return Ok(None);
        };
        let directory_copies = plan.checkpoint.as_ref().map_or(0, |checkpoint| {
            usize::from(checkpoint.directory.is_some())
                + usize::from(checkpoint.canonical_directory.is_some())
        });
        let mut graph = Self {
            original: original.clone(),
            schemas: ReadmittedSourceSchemaCatalog::prepare(request, directory_copies)?,
        };
        for image in &original.current.schemas {
            ReadmittedSourceSchemaCatalog::insert_unbound_image(
                &mut graph.schemas,
                image,
                &plan.config.schema.registry,
                request,
            )?;
        }
        if let Some(checkpoint) = &plan.checkpoint {
            for image in &checkpoint.branch_root_schema_images {
                ReadmittedSourceSchemaCatalog::insert_unbound_image(
                    &mut graph.schemas,
                    image,
                    &plan.config.schema.registry,
                    request,
                )?;
            }
        }
        for commit in &plan.tail_log {
            let input = commit
                .envelope()
                .recorded_original_inputs()
                .ok_or_else(|| corrupt("Home tail lacks original canonical inputs"))?;
            if let Some(image) = &input.result_image {
                if image.carrier_digest() != input.result_schema
                    || input.prestate_schema == input.result_schema
                {
                    return Err(corrupt("Home tail result carrier attribution disagrees").into());
                }
                ReadmittedSourceSchemaCatalog::insert_unbound_image(
                    &mut graph.schemas,
                    image,
                    &plan.config.schema.registry,
                    request,
                )?;
            } else if input.prestate_schema != input.result_schema {
                return Err(corrupt(
                    "schema-changing canonical publication lacks its result carrier",
                )
                .into());
            }
            graph.get(input.prestate_schema)?;
            let result = graph.get(input.result_schema)?;
            if !result.matches(&commit.envelope().schema_authority)
                || result.descriptor_semantics_version()
                    != commit.envelope().descriptor_semantics_version
            {
                return Err(
                    corrupt("Home tail schema role disagrees with its canonical envelope").into(),
                );
            }
        }
        for transition in plan.branch_transitions.transitions() {
            graph.get(
                transition
                    .schema_carrier()
                    .ok_or_else(|| corrupt("Home transition lacks its original schema role"))?,
            )?;
        }
        Ok(Some(graph))
    }

    pub(crate) fn bind_directories(
        &self,
        plan: &mut RecoveryPlan,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), RelationalRecoveryStop> {
        if let Some(checkpoint) = &mut plan.checkpoint {
            for directory in checkpoint
                .directory
                .iter_mut()
                .chain(checkpoint.canonical_directory.iter_mut())
            {
                // A plan clone retains its original immutable directory. The
                // attempt owns only this fixed-size binding; intrinsic manifest,
                // history and actual selected-read custody stay shared.
                *directory = crate::durability::data::NativeCheckpointDirectoryEdge::new(
                    directory.with_source_schemas(self.schemas.clone(), request)?,
                );
            }
        }
        Ok(())
    }

    pub fn bind_home_executables(
        &mut self,
        available: &contracts::content::registry::RelationalContentFormatRegistry,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), RelationalRecoveryStop> {
        if self
            .schemas
            .rows
            .values()
            .all(|schema| (*schema.registry().owner_content_formats()).is_bound_to(available))
        {
            return Ok(());
        }
        if Arc::get_mut(&mut self.schemas).is_none() {
            return Err(contracts::durability::data::recovery_errors::DurabilityError::new(
                contracts::durability::data::recovery_errors::RecoveryFailureClass::SchemaMismatch,
                "receiving codecs changed after the original schema graph was shared",
            )
            .into());
        }
        // Stage funded map edits before publishing them to this same unshared
        // catalog. Source registrations and its original catalog identity stay.
        let mut rows = self.schemas.rows.clone();
        for (digest, schema) in &self.schemas.rows {
            let bound = schema
                .bind_home_executables(available, request)
                .map_err(super::original_inputs::root_stop)?;
            if !Arc::ptr_eq(schema, &bound) {
                rows.insert_cloned_native_for_request(digest, &bound, *request)
                    .map_err(contracts::durability::data::recovery_stop::map_stop)?;
            }
        }
        Arc::get_mut(&mut self.schemas)
            .expect("unshared receiving schema catalog")
            .rows = rows;
        Ok(())
    }

    pub fn get(
        &self,
        digest: [u8; 32],
    ) -> Result<Arc<RelationalBranchRootSchemaAuthority>, RelationalRecoveryStop> {
        self.schemas
            .rows
            .get(&digest)
            .cloned()
            .ok_or_else(|| corrupt("original role names a missing schema carrier").into())
    }
}
