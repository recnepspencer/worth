use super::RelationalRuntime;

impl RelationalRuntime {
    pub(crate) fn configure_diagnostics_for_test(
        &mut self,
        configure: impl FnOnce(&mut crate::diagnostics::data::RelationalDiagnosticsProfile),
    ) {
        self.reconfigure(|configuration| {
            configuration.update(|config| configure(&mut config.diagnostics.profile));
        });
    }

    pub(crate) fn set_schema_registry_for_test(
        &mut self,
        registry: crate::schema::data::RelationalSchemaRegistry,
    ) {
        self.reconfigure(|configuration| {
            configuration.update(|config| config.schema.registry = registry);
        });
    }

    pub(crate) fn entity_history_len_for_test(
        &self,
        entity_id: crate::identity::data::EntityId,
    ) -> usize {
        self.partitions
            .acquire()
            .try_full_partition(entity_id.partition_id)
            .expect("fixture partition is resident")
            .and_then(|partition| {
                partition
                    .entity_arena
                    .metadata_history_at(entity_id.local_slot.0 as usize)
                    .map(|history| history.len())
            })
            .unwrap_or(0)
    }

    pub(crate) fn relation_history_len_for_test(
        &self,
        relation_id: crate::identity::data::RelationId,
    ) -> usize {
        self.partitions
            .acquire()
            .try_full_partition(relation_id.partition_id)
            .expect("fixture partition is resident")
            .and_then(|partition| {
                partition
                    .relation_arena
                    .metadata_history_at(relation_id.local_slot.0 as usize)
                    .map(|history| history.len())
            })
            .unwrap_or(0)
    }
}
