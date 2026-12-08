//! Canonical semantic content of an observed fact.
use super::*;
pub fn append_fact(
    entries: &mut Vec<CanonicalBasisEntry>,
    prefix: &str,
    fact: &WorthQueryApplicationObservedFact,
) {
    match fact {
        WorthQueryApplicationObservedFact::RelationFieldRevision(observed) => {
            kind(entries, prefix, "relation-field-revision");
            record(entries, prefix, "relation", observed.edge.relation_id);
            entity(entries, prefix, "source", observed.edge.from);
            entity(entries, prefix, "target", observed.edge.to);
            number_u64(
                entries,
                prefix,
                "relation-kind",
                u64::from(observed.kind.as_u32()),
            );
            optional_u64(
                entries,
                prefix,
                "revision",
                observed.revision.map(|r| r.version().0),
            );
            push(
                entries,
                format!("{prefix}.presence"),
                CanonicalBasisEntryKind::Value,
                observed
                    .revision
                    .map_or(CanonicalBasisValue::Null, |revision| {
                        text(match revision.presence() {
                            worth_relational::facade::runtime::RelationalFieldPresence::Present => {
                                "present"
                            }
                            worth_relational::facade::runtime::RelationalFieldPresence::Absent => {
                                "absent"
                            }
                        })
                    }),
            );
        }
        WorthQueryApplicationObservedFact::SourceReadAuthorization { observation } => {
            kind(entries, prefix, "source-read-authorization-v1");
            entity(entries, prefix, "principal", observation.key().principal);
            entity(entries, prefix, "scope", observation.key().scope);
            push(
                entries,
                format!("{prefix}.source"),
                CanonicalBasisEntryKind::Value,
                CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(observation.key().source)),
            );
            push(
                entries,
                format!("{prefix}.support"),
                CanonicalBasisEntryKind::Value,
                CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(observation.identity())),
            );
        }
        WorthQueryApplicationObservedFact::ManagedIndexSource { observation } => {
            kind(
                entries,
                prefix,
                if observation.has_verified_realized_footprint() {
                    "managed-verified-projected-candidate-content-v1"
                } else {
                    "managed-complete-source"
                },
            );
            if let Some(origin) = observation.key().influence {
                push(
                    entries,
                    format!("{prefix}.managed-parameters"),
                    CanonicalBasisEntryKind::Value,
                    CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(origin.parameters)),
                );
            }
            if observation.key().previous_output {
                kind(entries, &format!("{prefix}.basis"), "previous-output");
            } else if observation.key().applied_prefix {
                kind(entries, &format!("{prefix}.basis"), "applied-prefix");
            }
            entity(entries, prefix, "scope", observation.key().scope);
            push(
                entries,
                format!("{prefix}.source"),
                CanonicalBasisEntryKind::Value,
                CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(
                    observation.key().obligation,
                )),
            );
            if let Some(origin) = observation.key().influence {
                push(
                    entries,
                    format!("{prefix}.admitted-query-influence-v1"),
                    CanonicalBasisEntryKind::Value,
                    CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(origin.audience)),
                );
                push(
                    entries,
                    format!("{prefix}.projected-candidate-content-v1"),
                    CanonicalBasisEntryKind::Value,
                    CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(
                        origin.content.bytes(),
                    )),
                );
            } else {
                number_u64(
                    entries,
                    prefix,
                    "revision",
                    observation.native().source_revision().0,
                );
            }
        }
        WorthQueryApplicationObservedFact::ComponentSelection { observation } => {
            kind(entries, prefix, "scoped-native-components");
            push(
                entries,
                format!("{prefix}.content"),
                CanonicalBasisEntryKind::Value,
                CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(observation.commitment())),
            );
        }
        WorthQueryApplicationObservedFact::Aggregate { observation } => {
            aggregate::append_values(entries, prefix, observation)
        }
        WorthQueryApplicationObservedFact::DerivedSource { observation } => {
            derived_source::append_values(entries, prefix, observation)
        }
        WorthQueryApplicationObservedFact::IndexedRelationSelection { observation } => {
            kind(entries, prefix, "indexed-relation-selection");
            push(
                entries,
                format!("{prefix}.content"),
                CanonicalBasisEntryKind::Value,
                CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(observation.commitment())),
            );
        }
        WorthQueryApplicationObservedFact::OwnedChild { observation } => {
            kind(entries, prefix, "owned-child");
            push(
                entries,
                format!("{prefix}.content"),
                CanonicalBasisEntryKind::Value,
                CanonicalBasisValue::BytesDigest(CanonicalDigestId::new(observation.commitment())),
            );
        }
        WorthQueryApplicationObservedFact::StructuralWalk { observation } => {
            structural_walk::append_values(entries, prefix, observation)
        }
        WorthQueryApplicationObservedFact::SourcePublication { observation } => {
            source_publication::append(entries, prefix, observation)
        }
        WorthQueryApplicationObservedFact::CurrentOutput { observation } => {
            kind(entries, prefix, observation.answer.label());
            for (ordinal, selected) in observation.answer.entities().iter().enumerate() {
                entity(entries, prefix, &format!("selected.{ordinal}"), *selected);
            }
        }
        WorthQueryApplicationObservedFact::RetiredOutputEntity {
            entity_id,
            kind: entity_kind,
            created_at,
            deleted_at,
            ..
        } => {
            kind(entries, prefix, "retired-output-entity");
            entity(entries, prefix, "entity", *entity_id);
            number_u64(
                entries,
                prefix,
                "entity-kind",
                u64::from(entity_kind.as_u32()),
            );
            number_u64(entries, prefix, "created-at", created_at.as_u64());
            number_u64(entries, prefix, "deleted-at", deleted_at.as_u64());
        }
        WorthQueryApplicationObservedFact::AspectPresence {
            kind: entity_kind,
            present,
            ..
        } => aspect_presence::append(entries, prefix, *entity_kind, *present),
        WorthQueryApplicationObservedFact::SourceEntity { .. } => {
            kind(entries, prefix, "source-entity")
        }
        WorthQueryApplicationObservedFact::SourceAspectRevision {
            native_revision, ..
        } => {
            kind(entries, prefix, "source-aspect-revision");
            optional_u64(entries, prefix, "revision", *native_revision);
        }
        WorthQueryApplicationObservedFact::SourceFieldRevision {
            native_revision, ..
        } => {
            kind(entries, prefix, "source-field-revision");
            optional_u64(
                entries,
                prefix,
                "revision",
                native_revision.map(|revision| revision.version().0),
            );
            push(
                entries,
                format!("{prefix}.presence"),
                CanonicalBasisEntryKind::Value,
                native_revision.map_or(CanonicalBasisValue::Null, |revision| {
                    text(match revision.presence() {
                        worth_relational::facade::runtime::RelationalFieldPresence::Present => {
                            "present"
                        }
                        worth_relational::facade::runtime::RelationalFieldPresence::Absent => {
                            "absent"
                        }
                    })
                }),
            );
        }
        WorthQueryApplicationObservedFact::SourceAdjacencyRevision {
            native_revision,
            comparison_work_limit,
            endpoints,
            ..
        } => {
            kind(entries, prefix, "source-adjacency-revision");
            optional_u64(
                entries,
                prefix,
                "revision",
                native_revision.map(|revision| revision.0),
            );
            number(
                entries,
                prefix,
                "comparison-work-limit",
                *comparison_work_limit,
            );
            entities(entries, prefix, "endpoint", endpoints);
        }
        WorthQueryApplicationObservedFact::Entity { .. } => kind(entries, prefix, "entity"),
        WorthQueryApplicationObservedFact::Field {
            kind: field_kind,
            value,
            ..
        } => {
            kind(entries, prefix, "field");
            number_u64(
                entries,
                prefix,
                "entity-kind",
                u64::from(field_kind.as_u32()),
            );
            push(
                entries,
                format!("{prefix}.value"),
                CanonicalBasisEntryKind::Value,
                canonical_basis_value_for_aspect_value(value),
            );
        }
        WorthQueryApplicationObservedFact::AbsentField {
            kind: field_kind, ..
        } => {
            kind(entries, prefix, "absent-field");
            number_u64(
                entries,
                prefix,
                "entity-kind",
                u64::from(field_kind.as_u32()),
            );
        }
        WorthQueryApplicationObservedFact::OptionalAspectAbsent {
            kind: field_kind, ..
        } => {
            kind(entries, prefix, "optional-aspect-absent");
            number_u64(
                entries,
                prefix,
                "entity-kind",
                u64::from(field_kind.as_u32()),
            );
        }
        WorthQueryApplicationObservedFact::PersistentGroup { read, answer } => {
            super::persistent_group::append(entries, prefix, read, answer);
        }
        WorthQueryApplicationObservedFact::PersistentNameHistory { read, answer } => {
            super::persistent_name_history::append(entries, prefix, read, answer);
        }
        WorthQueryApplicationObservedFact::Relation {
            matching_relations, ..
        } => {
            kind(entries, prefix, "relation");
            relations(entries, prefix, "match", matching_relations);
        }
        WorthQueryApplicationObservedFact::Adjacency {
            maximum_work_units,
            relations: observed,
            ..
        } => {
            kind(entries, prefix, "adjacency");
            number(entries, prefix, "maximum-work-units", *maximum_work_units);
            number(entries, prefix, "relation-count", observed.len());
            for (index, relation) in observed.iter().enumerate() {
                record(
                    entries,
                    prefix,
                    &format!("relation.{index}.id"),
                    relation.relation_id,
                );
                entity(
                    entries,
                    prefix,
                    &format!("relation.{index}.from"),
                    relation.from,
                );
                entity(
                    entries,
                    prefix,
                    &format!("relation.{index}.to"),
                    relation.to,
                );
            }
        }
        WorthQueryApplicationObservedFact::IndexedEntitySelection { .. } => {
            indexed_selection::append(entries, prefix, fact)
        }
        WorthQueryApplicationObservedFact::WorkflowDefinitionPredecessor { .. }
        | WorthQueryApplicationObservedFact::WorkflowDefinitionCurrent { .. }
        | WorthQueryApplicationObservedFact::WorkflowInstanceCapacity { .. }
        | WorthQueryApplicationObservedFact::WorkflowHistoryBasis { .. } => {
            workflow_fact::append(entries, prefix, fact)
        }
    }
}
