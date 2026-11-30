//! Retain a savepoint's first edits to Query-owned authoring metadata.
use super::*;

type Correspondence = output_correspondence::WorthQueryApplicationOutputCorrespondenceCandidate;
type Naming = worth_query_execution_lineage::facade::persistent_naming::AuthoredOperationNaming;
type Attachments = worth_relational::facade::content::RelationalContentAttachments;

/// A scope retains only the prefix slots it actually overwrites. Its new
/// effects are discarded by truncating the append-only suffix.
pub(in super::super) struct AuthoringUndo {
    prefix: usize,
    staged_partition: Option<PartitionId>,
    creation_partition: Option<WorthQueryApplicationCreationPartition>,
    content_denial: Option<crate::domain_computation::primary_graph::WorthQueryValueDecodeDenial>,
    correspondence: Option<Correspondence>,
    names: Option<Naming>,
    content: Option<Attachments>,
    original: BTreeMap<usize, WorthQueryApplicationRealizedEffect>,
}

impl AuthoringUndo {
    pub(in super::super) fn open<S, O, I, Scope>(builder: &Builder<S, O, I, Scope>) -> Self {
        Self {
            prefix: builder.effects.len(),
            staged_partition: builder.savepoints.staged_partition,
            creation_partition: builder.creation_partition,
            content_denial: builder.content_denial,
            correspondence: None,
            names: None,
            content: None,
            original: BTreeMap::new(),
        }
    }

    pub(in super::super) fn output_changed(&mut self, before: &Correspondence) {
        self.correspondence.get_or_insert_with(|| before.clone());
    }

    pub(in super::super) fn names_changed(&mut self, before: &Naming) {
        self.names.get_or_insert_with(|| before.clone());
    }

    pub(in super::super) fn content_changed(&mut self, before: &Attachments) {
        self.content.get_or_insert_with(|| before.clone());
    }

    pub(in super::super) fn record(
        &mut self,
        slot: usize,
        prior: &WorthQueryApplicationRealizedEffect,
    ) {
        if slot < self.prefix {
            self.original.entry(slot).or_insert_with(|| prior.clone());
        }
    }

    pub(in super::super) fn adopt(&mut self, child: Self) {
        self.correspondence = self.correspondence.take().or(child.correspondence);
        self.names = self.names.take().or(child.names);
        self.content = self.content.take().or(child.content);
        for (slot, prior) in child.original {
            if slot < self.prefix {
                self.original.entry(slot).or_insert(prior);
            }
        }
    }

    pub(in super::super) fn restore<S, O, I, Scope>(self, builder: &mut Builder<S, O, I, Scope>) {
        builder.savepoints.staged_effect_count = self.prefix;
        builder.savepoints.staged_partition = self.staged_partition;
        builder.creation_partition = self.creation_partition;
        builder.content_denial = self.content_denial;
        if let Some(correspondence) = self.correspondence {
            builder.output_correspondence = correspondence;
        }
        if let Some(names) = self.names {
            builder.persistent_names = names;
        }
        if let Some(content) = self.content {
            builder.content_attachments = content;
        }
        for effect in builder.effects.drain(self.prefix..) {
            use WorthQueryApplicationRealizedEffect as Effect;
            match effect {
                Effect::CreateEntity { kind, key, .. }
                | Effect::CreateRelation { kind, key, .. } => {
                    builder.keys.remove(&(kind, key));
                }
                _ => {}
            }
        }
        builder.field_write_positions.discard_suffix(self.prefix);
        builder.case_transitions.retain(|_, groups| {
            groups.retain(|_, slots| slots.iter().all(|slot| *slot < self.prefix));
            !groups.is_empty()
        });
        builder.savepoints.creation_grants.split_off(&self.prefix);
        for (slot, original) in self.original {
            builder.effects[slot] = original;
        }
    }
}
