//! The bounded edit operation's schema and declared reads and effects.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

/// The edit's operation: it resolves the set or the entry it changes.
pub(in super::super) fn declare<Schema: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let operation = EditEntry::reference::<Schema>();
    crate::operation_authorization::require_body_editor(schema, operation)
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 4_096)
        .operation_read_entity(operation, Body::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
        )
        .operation_read_entity(operation, EntrySet::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(
                super::super::facts::FactsRecords,
                EntrySet,
                super::super::facts::EntrySetFacts,
                "EntrySetKey",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                EntrySet,
                super::super::facts::EntrySetFacts,
                "EntrySetWeight",
            ),
        )
        .operation_read_relation(operation, EntrySetMember::reference())
        .operation_read_entity(operation, SetEntry::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryNumber",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryRegion",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryValueBits",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryWork",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryFault",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                EntrySet,
                super::super::facts::EntrySetFacts,
                "EntrySetWeight",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryNumber",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryRegion",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryValueBits",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryWork",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, u64, _, _>(
                super::super::facts::FactsRecords,
                SetEntry,
                super::super::facts::SetEntryFacts,
                "EntryFault",
            ),
        )
        .operation_create(operation, SetEntry::reference())
        .operation_delete(operation, SetEntry::reference())
        .operation_link(operation, EntrySetMember::reference())
        .operation_unlink(operation, EntrySetMember::reference())
        .application_mutation_binding::<EntryEditBinding<Schema>>()
}
