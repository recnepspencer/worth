//! Scopes the write-fence court's observation of the handler's Realizes edge.
use std::cell::Cell;
use worth_relational::facade::identity::RelationId;

#[derive(Clone, Copy)]
enum Recording {
    Inactive,
    Active(Option<RelationId>),
}

thread_local! {
    static REALIZES_EDGE: Cell<Recording> = const { Cell::new(Recording::Inactive) };
}

pub(super) fn record_realizes_edge_during<T>(
    execute: impl FnOnce() -> T,
) -> (T, Option<RelationId>) {
    REALIZES_EDGE.with(|recording| {
        let _restore = RestoreRecording::start(recording);
        let outcome = execute();
        let Recording::Active(edge) = recording.get() else {
            unreachable!("edge recording is active while its guard is in scope");
        };
        (outcome, edge)
    })
}

pub(crate) fn observe(edge: RelationId) {
    REALIZES_EDGE.with(|recording| {
        if let Recording::Active(_) = recording.get() {
            recording.set(Recording::Active(Some(edge)));
        }
    });
}

#[must_use = "the guard restores the previous edge recording when dropped"]
struct RestoreRecording<'a> {
    recording: &'a Cell<Recording>,
    previous: Recording,
}

impl<'a> RestoreRecording<'a> {
    fn start(recording: &'a Cell<Recording>) -> Self {
        Self {
            recording,
            previous: recording.replace(Recording::Active(None)),
        }
    }
}

impl Drop for RestoreRecording<'_> {
    fn drop(&mut self) {
        self.recording.set(self.previous);
    }
}

#[test]
fn restores_previous_edge_recording_after_unwind() {
    use worth_foundational::facade::PartitionId;

    let outer_edge = RelationId::new(PartitionId(1), 1, 0);
    let inner_edge = RelationId::new(PartitionId(1), 2, 0);
    let (_, edge) = record_realizes_edge_during(|| {
        observe(outer_edge);
        let panic = std::panic::catch_unwind(|| {
            record_realizes_edge_during::<()>(|| {
                observe(inner_edge);
                panic!("interrupt the inner recording");
            })
        });
        assert!(panic.is_err());
    });
    assert_eq!(edge, Some(outer_edge));

    observe(inner_edge);
    assert!(matches!(REALIZES_EDGE.get(), Recording::Inactive));
}
