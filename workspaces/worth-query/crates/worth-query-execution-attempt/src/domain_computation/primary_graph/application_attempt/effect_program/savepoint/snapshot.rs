//! Checkpoint the authoring products that may still change after read sealing.
use super::*;

pub(super) struct AuthoringSnapshot {
    effects: Vec<WorthQueryApplicationRealizedEffect>,
    field_write_positions: FieldWriteIndex,
    case_transitions: case_transition::CaseTransitions,
    keys: BTreeSet<(worth_relational::facade::identity::KindId, String)>,
    output_correspondence:
        output_correspondence::WorthQueryApplicationOutputCorrespondenceCandidate,
    persistent_names:
        worth_query_execution_lineage::facade::persistent_naming::AuthoredOperationNaming,
    creation_partition: Option<WorthQueryApplicationCreationPartition>,
    creation_grants: BTreeMap<usize, Arc<()>>,
    content_attachments: worth_relational::facade::content::RelationalContentAttachments,
    content_denial: Option<crate::domain_computation::primary_graph::WorthQueryValueDecodeDenial>,
}

impl AuthoringSnapshot {
    pub(super) fn capture<S, O, I, Scope>(builder: &Builder<S, O, I, Scope>) -> Self {
        Self {
            effects: builder.effects.clone(),
            field_write_positions: builder.field_write_positions.clone(),
            case_transitions: builder.case_transitions.clone(),
            keys: builder.keys.clone(),
            output_correspondence: builder.output_correspondence.clone(),
            persistent_names: builder.persistent_names.clone(),
            creation_partition: builder.creation_partition,
            creation_grants: builder.savepoints.creation_grants.clone(),
            content_attachments: builder.content_attachments.clone(),
            content_denial: builder.content_denial,
        }
    }

    pub(super) fn restore<S, O, I, Scope>(self, builder: &mut Builder<S, O, I, Scope>) {
        let Self {
            effects,
            field_write_positions,
            case_transitions,
            keys,
            output_correspondence,
            persistent_names,
            creation_partition,
            creation_grants,
            content_attachments,
            content_denial,
        } = self;
        // Decision SourceFacts and the installed write grant were sealed when
        // this builder began. They are borrowed by lowering throughout.
        builder.effects = effects;
        builder.field_write_positions = field_write_positions;
        builder.case_transitions = case_transitions;
        builder.keys = keys;
        builder.output_correspondence = output_correspondence;
        builder.persistent_names = persistent_names;
        builder.creation_partition = creation_partition;
        builder.savepoints.creation_grants = creation_grants;
        builder.content_attachments = content_attachments;
        builder.content_denial = content_denial;
    }
}
