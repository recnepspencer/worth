//! Exercise the serving head, undo frontier and original receipts across abrupt Directory reopens.
use super::{
    close, expected_head::head, local_principal, open, outputs, schema::ReadOutput, Program,
    INHERITING, OVERRIDING,
};
use std::{num::NonZeroUsize, path::Path};
use worth_dst::{Rng, Seed};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock, undo::UndoCursor,
        workspace::WorkspaceHeadReceipt, OwnedWorkspaceGesture, WorkspaceGestureAdoption,
        WorthQueryHomeOpenDisposition, WorthQueryOwnedSessionSnapshot,
    },
    Home, Session,
};
use worth_runtime_world::facade::{HomeRootManifest, PinId};

mod batch;

use batch::{commit, Batch};

const LABEL: &str = "Adjust values";

#[derive(Clone, Copy, Debug)]
enum Action {
    Commit,
    Replay,
    Preview(Settlement),
    Undo,
    Redo,
    Reopen,
}

#[derive(Clone, Copy, Debug)]
enum Settlement {
    Adopt,
    Cancel,
    Abandon,
}

#[test]
fn serving_history_and_receipts_survive_interleaved_gestures_and_unclean_reopens() {
    use Action::*;
    use Settlement::*;
    for seed in [0xA11CE, 0x5E771E, 0xC01D] {
        let path = worth_harness::tooling::fixture_path::unique_path("workspace-crash-reopen");
        let mut rng = Seed::new(seed).rng();
        // Every schedule crosses a crash with both an abandoned fork and a redo tip.
        let required = [
            Commit,
            Preview(Adopt),
            Undo,
            Preview(Abandon),
            Redo,
            Replay,
            Preview(Cancel),
            Reopen,
        ];
        let interleaved = std::array::from_fn::<_, 8, _>(|_| {
            rng.pick(&[
                Commit,
                Replay,
                Preview(Adopt),
                Preview(Cancel),
                Preview(Abandon),
                Undo,
                Redo,
                Reopen,
            ])
        });
        run(
            &path,
            seed,
            &mut rng,
            required.into_iter().chain(interleaved),
        );
        std::fs::remove_dir_all(path).unwrap();
    }
}

fn run(path: &Path, seed: u64, rng: &mut Rng, actions: impl Iterator<Item = Action>) {
    let clock = WorthQueryAdmissionClock::system();
    let mut home = open(Some(path), &clock);
    let mut history = History::new(&serving(&home, &clock));
    let mut next_key = 1;
    history.commit(vec![commit(&serving(&home, &clock), &mut next_key)], None);
    for (step, action) in actions.enumerate() {
        eprintln!("seed {seed:#x}, step {step}: {action:?}");
        let session = serving(&home, &clock);
        let before = history.assert_serving(&session);
        match action {
            Action::Commit => {
                let batch = commit(&session, &mut next_key);
                history.commit(vec![batch], None);
                assert_eq!(
                    session.undo().cursor().unwrap().head.generation(),
                    before.head.generation() + 1
                );
            }
            Action::Replay => replay_in_serving_and_gesture(&session, history.pick_batch(rng)),
            Action::Preview(settlement) => {
                let prior_pins =
                    matches!(settlement, Settlement::Abandon).then(|| frontier_pins(&home));
                let orphan = preview(&session, &mut history, settlement, rng, &mut next_key);
                if let Some(orphan) = orphan {
                    drop(session);
                    home = reopen(home, path, &clock, Some(orphan));
                    assert_eq!(frontier_pins(&home), prior_pins.unwrap());
                    assert_recovered(&home, &clock, &history, rng);
                }
            }
            Action::Undo | Action::Redo => history.navigate(&session, before, action),
            Action::Reopen => {
                let prior_pins = frontier_pins(&home);
                drop(session);
                home = reopen(home, path, &clock, None);
                assert_eq!(frontier_pins(&home), prior_pins);
                assert_recovered(&home, &clock, &history, rng);
            }
        }
    }
    history.assert_serving(&serving(&home, &clock));
    close(home);
}

fn serving<'home>(
    home: &'home Home<Program>,
    clock: &WorthQueryAdmissionClock,
) -> Session<'home, Program> {
    home.local_session(local_principal(), clock).unwrap()
}

fn reopen(
    home: Home<Program>,
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    orphan: Option<u64>,
) -> Home<Program> {
    let before = serving(&home, clock).undo().cursor().unwrap();
    let wire = before.head.expected_head().to_opaque_string().unwrap();
    drop(home);
    let home = open(Some(path), clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let session = serving(&home, clock);
    let after = session.undo().cursor().unwrap();
    assert_eq!(after.head.expected_head().to_opaque_string().unwrap(), wire);
    assert_eq!(after.can_undo, before.can_undo);
    assert_eq!(after.can_redo, before.can_redo);
    assert_eq!(after.next_undo_label, before.next_undo_label);
    assert_eq!(after.next_redo_label, before.next_redo_label);
    assert!(session.workspace().unsettled_gestures().unwrap().is_empty());
    if let Some(orphan) = orphan {
        assert!(home
            .branches()
            .installed_product_branches(&session)
            .unwrap()
            .branches()
            .iter()
            .all(|branch| branch.lifecycle_incarnation().ordinal() != orphan));
    }
    drop(session);
    home
}

fn frontier_pins(home: &Home<Program>) -> Vec<(PinId, HomeRootManifest)> {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(32 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let request = ExecutionRequest::serial(&serial);
    let pins = home.storage().frontier_pins().unwrap();
    let page = pins
        .list(&request, None, NonZeroUsize::new(16).unwrap())
        .unwrap();
    assert!(page.next_after().is_none(), "the court holds few pins");
    page.pins()
        .iter()
        .map(|&pin| (pin, pins.read(&request, pin).unwrap()))
        .collect()
}

fn assert_recovered(
    home: &Home<Program>,
    clock: &WorthQueryAdmissionClock,
    history: &History,
    rng: &mut Rng,
) {
    let session = serving(home, clock);
    history.assert_serving(&session);
    history.pick_batch(rng).assert_replay(&session);
}

fn preview(
    session: &Session<'_, Program>,
    history: &mut History,
    settlement: Settlement,
    rng: &mut Rng,
    next_key: &mut u64,
) -> Option<u64> {
    let before = history.assert_serving(session);
    let owner = session.clone().into_owned();
    let gesture = owner.begin_gesture(LABEL).unwrap();
    let (preview_branch, previews, preview_head) = gesture.with_session(|fork| {
        let previews = (0..=rng.below(3))
            .map(|_| commit(fork, next_key))
            .collect::<Vec<_>>();
        (fork.branch(), previews, head(fork))
    });
    assert_eq!(head(session), before.head);
    assert_eq!(outputs(session), history.steps[history.position].values);
    match settlement {
        Settlement::Adopt => {
            let receipt = adopt(gesture, previews.last().unwrap().values);
            assert_eq!(receipt.branch, preview_branch);
            assert_eq!(&receipt.commit, preview_head.selected_commit());
            let cursor = owner.undo().cursor().unwrap();
            assert_eq!(cursor.head, preview_head);
            history.commit(previews, Some(LABEL));
            owner
                .with_session(|serving| history.assert_serving(serving))
                .unwrap();
        }
        Settlement::Cancel => {
            gesture
                .cancel()
                .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
            assert_eq!(history.assert_serving(session), before);
            assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());
        }
        Settlement::Abandon => {
            drop(gesture);
            assert_eq!(
                owner.workspace().unsettled_gestures().unwrap(),
                [preview_branch]
            );
            return Some(preview_branch.occurrence_ordinal());
        }
    }
    None
}

fn adopt(
    gesture: OwnedWorkspaceGesture<super::schema::Schema, Program>,
    expected: [u64; 2],
) -> WorkspaceHeadReceipt {
    match gesture
        .adopt_and_pin()
        .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
    {
        WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot } => {
            assert_pinned_outputs(&snapshot, expected);
            assert_eq!(snapshot.selected_commit(), &receipt.commit);
            receipt
        }
        WorkspaceGestureAdoption::CommittedWithoutPin(receipt) => receipt,
        WorkspaceGestureAdoption::Unchanged { .. } => panic!("the fork committed previews"),
    }
}

fn replay_in_serving_and_gesture(session: &Session<'_, Program>, batch: &Batch) {
    let before = session.undo().cursor().unwrap();
    batch.assert_replay(session);
    let owner = session.clone().into_owned();
    let gesture = owner.begin_gesture(LABEL).unwrap();
    gesture.with_session(|fork| batch.assert_replay(fork));
    let WorkspaceGestureAdoption::Unchanged {
        receipt,
        snapshot,
        pending_cleanup,
    } = gesture
        .adopt_and_pin()
        .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
    else {
        panic!("a replay-only gesture must settle unchanged");
    };
    assert_eq!(receipt.branch, session.branch());
    assert_eq!(&receipt.commit, before.head.selected_commit());
    assert!(pending_cleanup.is_none());
    if let Some(snapshot) = snapshot {
        assert_eq!(snapshot.selected_commit(), &receipt.commit);
        assert_pinned_outputs(&snapshot, outputs(session));
    }
    assert_eq!(session.undo().cursor().unwrap(), before);
    assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());
}

fn assert_pinned_outputs(
    snapshot: &WorthQueryOwnedSessionSnapshot<super::schema::Schema, Program>,
    expected: [u64; 2],
) {
    assert_eq!(
        [INHERITING, OVERRIDING].map(|owner| {
            let rows = snapshot.query(ReadOutput { owner }).unwrap();
            assert_eq!(rows.len(), 1);
            rows[0].value
        }),
        expected
    );
}

struct History {
    steps: Vec<Step>,
    position: usize,
}

struct Step {
    commit: RecordedCommitIdentity,
    values: [u64; 2],
    batches: Vec<Batch>,
    label: Option<&'static str>,
}

impl History {
    fn new(session: &Session<'_, Program>) -> Self {
        Self {
            steps: vec![Step {
                commit: (*head(session).selected_commit()).into(),
                values: [0, 0],
                batches: Vec::new(),
                label: None,
            }],
            position: 0,
        }
    }

    fn commit(&mut self, batches: Vec<Batch>, label: Option<&'static str>) {
        let last = batches.last().unwrap();
        self.position += 1;
        self.steps.truncate(self.position);
        self.steps.push(Step {
            commit: last.commit_identity(),
            values: last.values,
            batches,
            label,
        });
    }

    fn pick_batch(&self, rng: &mut Rng) -> &Batch {
        let admitted = self.steps[..=self.position]
            .iter()
            .flat_map(|step| &step.batches)
            .collect::<Vec<_>>();
        rng.pick(&admitted)
    }

    fn assert_serving(&self, session: &Session<'_, Program>) -> UndoCursor {
        let step = &self.steps[self.position];
        let cursor = session.undo().cursor().unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*cursor.head.selected_commit()),
            step.commit
        );
        assert_eq!(cursor.can_undo, self.position > 0);
        let redo = self.steps.get(self.position + 1);
        assert_eq!(cursor.can_redo, redo.is_some());
        assert_eq!(cursor.next_undo_label.as_deref(), step.label);
        assert_eq!(
            cursor.next_redo_label.as_deref(),
            redo.and_then(|step| step.label)
        );
        assert_eq!(outputs(session), step.values);
        cursor
    }

    fn navigate(&mut self, session: &Session<'_, Program>, before: UndoCursor, action: Action) {
        let undo = session.undo();
        let outcome = match action {
            // Keep the first keyed publication available as a replay candidate.
            Action::Undo if self.position > 1 => {
                self.position -= 1;
                undo.undo(before.head)
            }
            Action::Redo if self.position + 1 < self.steps.len() => {
                self.position += 1;
                undo.redo(before.head)
            }
            _ => return,
        }
        .unwrap();
        assert_eq!(outcome.previous_head, before.head);
        assert_eq!(
            outcome.current_head.generation(),
            before.head.generation() + 1
        );
        assert!(outcome.audit_refusal.is_none(), "{outcome:?}");
        let serving = self.assert_serving(session);
        assert_eq!(outcome.current_head, serving.head);
        assert_eq!(outcome.cursor, serving);
    }
}
