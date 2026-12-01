//! Which part of the platform owns each kind of record one primary graph holds.
use worth_relational::facade::identity::KindId;
use worth_relational::facade::lineage::PersistentNameSubjectKind;

/// The owner of a kind of record, which is what a merge of two branches does with
/// the records of that kind.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PrimaryGraphKindOwner {
    /// The schema's own records. They merge by the program's policies.
    Application,
    /// Workflow definitions, instances and their history. The workflow engine
    /// decides how they merge.
    Workflow,
    /// The schema's records whose continuity is governed by persistent naming.
    Naming,
    /// What a commit recomputes from the records it settles, on every branch alike.
    RecomputedIndex,
    /// What one branch records of its own requests, dispatches, completions and
    /// program. It is no other branch's, so it stays where it is.
    BranchCustody,
}

impl super::WorthQueryPrimaryGraphLayout {
    /// The owner of an entity kind. `None` is a kind this layout never lowered.
    pub fn entity_kind_owner(&self, kind: KindId) -> Option<PrimaryGraphKindOwner> {
        if self.is_application_entity_kind(kind) {
            return Some(self.application_owner(PersistentNameSubjectKind::Entity, kind));
        }
        if self.workflow.owns_entity_kind(kind) {
            return Some(PrimaryGraphKindOwner::Workflow);
        }
        if self.physical_roles.recomputes_entity_kind(kind) {
            return Some(PrimaryGraphKindOwner::RecomputedIndex);
        }
        let custody = [
            self.provider_idempotency.entity_kind,
            self.provider_dispatch_outbox.entity_kind,
            self.provider_inbound_completion.kind,
            self.provider_aftermath_causality.entity_kind,
            self.program_activation.entity_kind,
            self.bootstrap_publication.kind,
        ];
        custody
            .contains(&kind)
            .then_some(PrimaryGraphKindOwner::BranchCustody)
    }

    /// Whether records of `kind` are the outbound effects a branch's commits send:
    /// a commit that holds one dispatched something no later commit takes back.
    pub fn sends_external_effect(&self, kind: KindId) -> bool {
        kind == self.provider_dispatch_outbox.entity_kind
    }

    /// An original or inbound completion whose committed aftermath is local.
    pub fn holds_committed_aftermath(&self, kind: KindId) -> bool {
        kind == self.provider_aftermath_causality.entity_kind
            || kind == self.provider_inbound_completion.kind
    }

    /// The owner of a relation kind. `None` is a kind this layout never lowered.
    pub fn relation_kind_owner(&self, kind: KindId) -> Option<PrimaryGraphKindOwner> {
        if self.is_application_relation_kind(kind) {
            return Some(self.application_owner(PersistentNameSubjectKind::Relation, kind));
        }
        if self.workflow.owns_relation_kind(kind) {
            return Some(PrimaryGraphKindOwner::Workflow);
        }
        self.physical_roles
            .recomputes_relation_kind(kind)
            .then_some(PrimaryGraphKindOwner::RecomputedIndex)
    }

    fn application_owner(
        &self,
        subject: PersistentNameSubjectKind,
        kind: KindId,
    ) -> PrimaryGraphKindOwner {
        let named = self
            .persistent_names
            .as_ref()
            .is_some_and(|names| names.scheme_for_kind(subject, kind).is_some());
        match named {
            true => PrimaryGraphKindOwner::Naming,
            false => PrimaryGraphKindOwner::Application,
        }
    }
}
