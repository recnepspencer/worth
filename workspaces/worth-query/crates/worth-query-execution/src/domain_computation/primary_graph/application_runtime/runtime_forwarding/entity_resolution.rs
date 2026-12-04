//! Thin forwarding shims for `entity_resolution` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_entity_resolution_product {
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    use worth_query_execution_query::facade::domain_computation::primary_graph::entity_resolution::ApplicationSchema;
    use worth_query_execution_query::facade::domain_computation::primary_graph::entity_resolution::WorthQueryApplicationEntityIdentity;
    use worth_query_execution_query::facade::domain_computation::primary_graph::entity_resolution::WorthQueryEntityResolutionDenial;
    use worth_query_execution_query::facade::domain_computation::primary_graph::entity_resolution::WorthQueryPrincipalResolutionMode;
    use worth_query_execution_query::facade::domain_computation::primary_graph::entity_resolution::WorthQueryRequestScope;
    impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
        pub fn resolve_query_read_scope<
            Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection,
        >(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            field: Field,
            value: Field::Value,
            request: &WorthQueryRequestScope,
        ) -> Result<
            (
                WorthQueryApplicationEntityIdentity<Schema, Field::Entity>,
                worth_relational::facade::runtime::RelationalPinnedRead,
            ),
            WorthQueryEntityResolutionDenial,
        > {
            self.inner
                .resolve_query_read_scope(phase, field, value, request)
        }

        pub fn resolve_entity<Aspect, Entity, Field, Value>(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            field: Field,
            value: Value,
            request: &WorthQueryRequestScope,
            mode: WorthQueryPrincipalResolutionMode,
        ) -> Result<
            WorthQueryApplicationEntityIdentity<Schema, Entity>,
            WorthQueryEntityResolutionDenial,
        >
        where
            Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
                Entity = Entity,
                Aspect = Aspect,
                Value = Value,
            >,
        {
            self.inner
                .resolve_entity::<Aspect, Entity, Field, Value>(phase, field, value, request, mode)
        }
    }
}
