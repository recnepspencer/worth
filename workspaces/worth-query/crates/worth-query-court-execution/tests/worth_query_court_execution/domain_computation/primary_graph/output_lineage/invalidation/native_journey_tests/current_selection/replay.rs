//! Replay actual Native registration and retirement observations in Lean.
use super::*;

#[derive(Default)]
pub(super) struct SelectionReplay {
    events: Vec<(usize, u64)>,
    revisions: Vec<(Arc<dyn Send + Sync>, usize)>,
}

impl SelectionReplay {
    pub(super) fn observe_publication(
        &mut self,
        owner: &SourceInvalidationOwner,
        head: &PositionedRelationalSnapshot,
        member: &RecordedSettlementIdentity,
        entity: EntityId,
    ) {
        let (witness, slot) = owner
            .output_selection_witness_for_test(head, member.source_for_test())
            .unwrap()
            .expect("readmission installed the family witness");
        assert_eq!(slot, member.slot());
        assert!(self
            .revisions
            .iter()
            .all(|(old, _)| !Arc::ptr_eq(old, &witness)));
        self.revisions.push((witness, slot));
        self.events.push((slot, entity.local_slot_value()));
    }

    pub(super) fn publication(
        &self,
        scope: EntityId,
        consumer: &RecordedSettlementIdentity,
        ordinal: usize,
        marked: bool,
        result: FullVerificationDecision,
    ) {
        if std::env::var_os("WORTH_SELECTION_LEAN_REPLAY").is_none() {
            return;
        }
        let key = selection_key(scope);
        let row = consumer.slot();
        let group = format!("[⟨[({key}, {ordinal})], [{row}]⟩]");
        let current = result == FullVerificationDecision::Current;
        for (index, (_, slot)) in self.revisions.iter().enumerate() {
            let revision = index + 1;
            let events = &self.events[..revision];
            println!("example : (replayReadmissions {group} {key} {events:?}).current_output_publications {key} = some ⟨{slot}, {revision}⟩ := by decide");
        }
        let events = &self.events;
        println!("example : let actual := replayReadmissions {group} {key} {events:?}; actual.image.marks.settlements.contains ({row}, {ordinal}) = {marked} ∧ compareFamily initialFamily actual {key} = {current} := by decide");
    }

    pub(super) fn retirement(
        &self,
        scope: EntityId,
        retired: EntityId,
        surviving: &[EntityId],
        posting: (usize, usize),
        marked: bool,
        result: FullVerificationDecision,
    ) {
        if std::env::var_os("WORTH_SELECTION_LEAN_REPLAY").is_none() {
            return;
        }
        let key = selection_key(scope);
        let entity = retired.local_slot_value();
        let lifecycle = entity * 2 + 1;
        let (row, ordinal) = posting;
        let surviving = surviving
            .iter()
            .map(|entity| entity.local_slot_value())
            .collect::<Vec<_>>();
        let current = result == FullVerificationDecision::Current;
        let events = &self.events;
        println!("example : let before := replayReadmissions [] {key} {events:?}; let after := retireFamily before [⟨[({lifecycle}, {ordinal})], [{row}]⟩] {lifecycle} {entity}; distinctMembers after.currentEntities = {surviving:?} ∧ after.image.marks.settlements.contains ({row}, {ordinal}) = {marked} ∧ compareFamily before after {key} = {current} := by decide");
    }
}

fn selection_key(scope: EntityId) -> u64 {
    scope.local_slot_value() * 2
}
