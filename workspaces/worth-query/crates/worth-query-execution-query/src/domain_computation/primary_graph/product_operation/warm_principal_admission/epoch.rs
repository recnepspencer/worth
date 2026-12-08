//! A principal epoch advances only over contiguous, exact native publications.
use std::{collections::BTreeSet, sync::Mutex};
use worth_foundational::facade::AspectKey;
use worth_relational::facade::{
    history::{CommitId, RelationalDescriptiveTouch as Touch},
    identity::KindId,
    publication::CommitTouchPublication,
    transactions::RecordRef,
};

pub(super) struct BranchAdmissionEpoch {
    // None permanently invalidates this epoch. The next admission must mint one
    // at its freshly resolved basis.
    head: Mutex<Option<CommitId>>,
    authority_kinds: BTreeSet<KindId>,
    authority_aspects: BTreeSet<AspectKey>,
}

const MAX_EXACT_TOUCHES: usize = 64;

impl BranchAdmissionEpoch {
    pub(super) fn new(
        head: CommitId,
        authority_kinds: BTreeSet<KindId>,
        authority_aspects: BTreeSet<AspectKey>,
    ) -> Self {
        Self {
            head: Mutex::new(Some(head)),
            authority_kinds,
            authority_aspects,
        }
    }

    pub(super) fn holds_at(&self, selected: CommitId) -> bool {
        self.head.lock().is_ok_and(|head| *head == Some(selected))
    }

    pub(super) fn observe(&self, publication: CommitTouchPublication<'_>) {
        self.observe_settled(
            publication.commit(),
            publication.first_parent(),
            publication.touches(),
        );
    }

    fn observe_settled(
        &self,
        commit: CommitId,
        first_parent: Option<CommitId>,
        touches: Option<&[Touch]>,
    ) {
        let Ok(mut head) = self.head.lock() else {
            return;
        };
        let Some(parent) = head.take() else { return };
        if commit == parent {
            *head = Some(parent);
        } else if first_parent == Some(parent)
            && touches.is_some_and(|touches| {
                touches.len() <= MAX_EXACT_TOUCHES
                    && touches.iter().all(|touch| self.preserves_epoch(touch))
            })
        {
            *head = Some(commit);
        }
    }

    fn preserves_epoch(&self, touch: &Touch) -> bool {
        match touch {
            Touch::AspectRevision {
                record: RecordRef::Entity(_),
                aspect,
            } => !self.authority_aspects.contains(aspect),
            Touch::FieldRevision {
                record: RecordRef::Entity(_),
                kind,
                ..
            }
            | Touch::IndexMembership { kind, .. } => !self.authority_kinds.contains(kind),
            // Resource, role and ReBAC relations can be application-defined.
            // Treat relations, lifecycle changes and unknown shapes as authority.
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_or_missing_publication_never_proves_the_new_head() {
        let (initial, successor, next) = (CommitId(1), CommitId(2), CommitId(3));
        let epoch = BranchAdmissionEpoch::new(initial, BTreeSet::new(), BTreeSet::new());
        assert!(epoch.holds_at(initial));
        assert!(!epoch.holds_at(successor));
        epoch.observe_settled(successor, Some(initial), Some(&[]));
        assert!(epoch.holds_at(successor));
        epoch.observe_settled(next, Some(successor), None);
        assert!(!epoch.holds_at(next));
        assert!(!epoch.holds_at(successor));
    }

    #[test]
    fn a_revocation_or_role_publication_ends_the_epoch() {
        let initial = CommitId(1);
        let successor = CommitId(2);
        let aspect = AspectKey::new("StandingRole").unwrap();
        let epoch =
            BranchAdmissionEpoch::new(initial, BTreeSet::new(), BTreeSet::from([aspect.clone()]));
        let role = Touch::AspectRevision {
            record: RecordRef::Entity(worth_relational::facade::identity::EntityId::new(
                worth_relational::facade::identity::PartitionId::main(),
                1,
                1,
            )),
            aspect,
        };
        epoch.observe_settled(successor, Some(initial), Some(&[role]));
        assert!(!epoch.holds_at(initial));
        assert!(!epoch.holds_at(successor));
    }
}
