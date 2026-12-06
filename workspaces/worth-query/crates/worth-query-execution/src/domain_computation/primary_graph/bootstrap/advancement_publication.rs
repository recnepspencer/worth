use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_query::facade::ports::QueryExecutionRuntimeInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphBootstrap<Schema> {
    /// The phase witnesses the caller's scope around inline Relational publication.
    pub(in crate::domain_computation::primary_graph) fn publish_with_resource_support(
        mut self,
        phase: &super::super::WorthQueryBootstrapAdvancementPhase<'_>,
        runtime: &mut WorthQueryExecutionRuntime,
        authority: &WorthQueryExecutionInstallationAuthority,
    ) -> Result<
        (
            WorthQueryPrimaryGraphPublication,
            super::super::provider::WorthQueryPrimaryGraphResourceSupport,
        ),
        WorthQueryPrimaryGraphInstallationDenial,
    > {
        self.validate_publication_target(runtime, authority)?;
        let publication = home_publication::publish(&mut self, phase)?;
        runtime.install_primary_graph(self.graph);
        Ok((publication, self.resource_support))
    }

    /// Borrowed Home preparation retains the graph and acknowledged seed state
    /// if publication stops. The caller cannot retry a failed seed batch.
    pub(in crate::domain_computation::primary_graph) fn publish_home_bootstrap_rows(
        &mut self,
        phase: &super::super::WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<WorthQueryPrimaryGraphPublication, WorthQueryPrimaryGraphInstallationDenial> {
        let request = phase.execution_request();
        let execution = &request;
        if self.seed_batch_failed {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::RelationalCommitRejected,
                "a previous installation seed batch failed",
            ));
        }
        if let Some(publication) = &self.recovered_publication {
            return Ok(publication.clone());
        }
        if self.rows.is_empty()
            && self.committed_principal_count == 0
            && !declares_global_principal_registry::<Schema>()?
        {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::EmptyBootstrap,
                "at least one application principal binding is required",
            ));
        }
        let selected_sources = self.take_selected_sources();
        let has_pending_seed = !self.rows.is_empty()
            || !self.typed_rows.entity_rows.is_empty()
            || !self.typed_rows.relation_rows.is_empty();
        if selected_sources.is_some() && !has_pending_seed {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::EmptyBootstrap,
                "initial Source construction requires a nonempty next seed batch",
            ));
        }
        let row_count = self.committed_principal_count + self.rows.len();
        let entity_count = self.committed_entity_count + self.typed_rows.entity_rows.len();
        let relation_count = self.committed_relation_count + self.typed_rows.relation_rows.len();
        let principal_identity_index_count = self
            .graph
            .layout_ref()
            .principal_bindings()
            .map(|(_, binding)| binding.index_id)
            .collect::<BTreeSet<_>>()
            .len();
        let application_equality_index_count = self
            .graph
            .layout_ref()
            .equality_index_ids()
            .collect::<BTreeSet<_>>()
            .len();
        let index_ids = self
            .graph
            .integration_handle()
            .primary_index_ids_ref()
            .to_vec();
        self.seed_batch_failed = true;
        if has_pending_seed {
            let initialization = selected_sources
                .as_ref()
                .map(|selected| self.source_initialization_for(selected));
            self.commit_seed_batch_once(execution, initialization)?;
        } else if let Some(seed) = self.program_activation_seed.take() {
            self.last_seed_commit_id = Some(commit_initial_program_activation(
                execution,
                &self.graph,
                seed,
            )?);
        }
        let commit_id = self.last_seed_commit_id.ok_or_else(|| {
            primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::EmptyBootstrap,
                "bootstrap requires a branch seed or initial program activation",
            )
        })?;
        build_identity_indexes(execution, &self.graph, commit_id, &index_ids)?;
        let binding_identity = self.graph.binding_identity().clone();
        let publication = <WorthQueryPrimaryGraphPublication as worth_query_execution_lineage::facade::ports::PrimaryGraphPublicationInternalPort>::from_parts(
            binding_identity,
            row_count,
            principal_identity_index_count,
            application_equality_index_count,
            entity_count,
            relation_count,
            commit_id,
        );
        self.seed_batch_failed = false;
        Ok(publication)
    }
}

fn declares_global_principal_registry<Schema: ApplicationSchema>(
) -> Result<bool, WorthQueryPrimaryGraphInstallationDenial> {
    use worth_query_declaration::facade::application_schema::ApplicationSchemaMember;
    let declaration = Schema::global_declaration().map_err(|cause| {
        primary_graph_denial(
            WorthQueryPrimaryGraphInstallationDenialKind::InvalidSchemaMember,
            format!("{cause:?}"),
        )
    })?;
    Ok(declaration.is_some_and(|declaration| {
        declaration.erased().members().iter().any(|member| {
            matches!(
                member,
                ApplicationSchemaMember::PrincipalBinding {
                    global_source: None,
                    ..
                }
            )
        })
    }))
}
