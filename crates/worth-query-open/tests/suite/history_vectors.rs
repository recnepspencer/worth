//! Executable conformance with the Lean model of the history tree
//! (`proofs/lean/HostSoundness/HistoryInterleaving.lean`): the steps of its
//! vector are read from the Lean source, taken by sessions of a live home,
//! and the tree each leaves is compared with the one the model computes.

use worth_query_host::{Acted, BranchId, CommitId, Error, HistoryStep, Home, Run, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{
    config, open_on, principal, text, Cad, CadOp, CadOps, EditCad, EDITOR, VIEWER,
};
use super::lean_vectors::{definition, numbers};

const HISTORY: &str =
    include_str!("../../../../proofs/lean/HostSoundness/HistoryInterleaving.lean");

/// The width of one row: who acts, the step and its operands, then the
/// refusal, main's head and redo tip, the number of recorded lines, and
/// three recorded lines of five numbers each.
const ROW: usize = 24;

/// How many recorded lines the vector's home retains.
const RETENTION: usize = 2;

/// The step in which retention runs on its own in the model. Production
/// runs it inside the step that opened the line, so the tree is compared
/// after both.
const TRUNCATE: usize = 4;

/// A live home whose branches and commits answer to the model's numbers,
/// which count both in the order they were made.
struct Tree {
    /// The writer, the viewer and the stranger.
    sessions: [Session<Cad>; 3],
    /// A second session of the writer's that only reads the tree.
    watcher: Session<Cad>,
    branches: Vec<BranchId>,
    commits: Vec<CommitId>,
    _home: Home<Cad>,
}

fn name(bookmark: usize) -> String {
    format!("mark {bookmark}")
}

/// The model's code for what a step answered.
fn refusal(answer: Result<Option<HistoryStep>, Error>) -> usize {
    match answer {
        Ok(Some(HistoryStep::ChoiceRequired(open))) => panic!("a choice was left open: {open:?}"),
        // The model holds no boundary: a truncated line is an unknown one.
        Ok(Some(HistoryStep::TruncatedBoundary)) => 2,
        Ok(_) => 0,
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized => 1,
        Err(ref e) if e.code() == "HOST_UNKNOWN_BOOKMARK" => 3,
        Err(ref e) if e.code() == "HOST_BRANCH_NAME_TAKEN" => 6,
        Err(ref __e) if __e.code() == "REL_NOTHING_TO_UNDO" => 4,
        Err(ref __e) if __e.code() == "REL_NOTHING_TO_REDO" => 5,
        Err(other) => panic!("the model has no refusal for {other:?}"),
    }
}

impl Tree {
    fn open() -> Self {
        let home = open_on(
            RamMedia::new(&RamDisk::new()),
            config().delivery(worth_query_open::DeliveryPolicy {
                recent_steps: RETENTION,
                ..Default::default()
            }),
        );
        let editor = principal(&home, "writer", EDITOR);
        let viewer = principal(&home, "viewer", VIEWER);
        let stranger = home
            .govern(|tx| tx.set_principal(b"stranger", true))
            .unwrap()
            .0;
        let sessions = [editor, viewer, stranger].map(|who| home.session(who).unwrap());
        let watcher = home.session(editor).unwrap();
        Self {
            commits: vec![watcher.pin().unwrap().commit()],
            branches: vec![MAIN],
            sessions,
            watcher,
            _home: home,
        }
    }

    /// Takes the step `op` for `who`, on the line its operands name.
    fn step(&self, at: usize, who: usize, [op, a, b, _]: [usize; 4]) -> usize {
        let session = &self.sessions[who];
        let history = &session;
        // Going to a bookmark and removing one name no line: main is as good
        // a place to stand as any, and retention never counts it.
        let line = self.branches[if op < 4 || op == 5 { a } else { 0 }];
        if session.current_branch().unwrap() != line {
            let step = history.history().checkout(line).unwrap();
            if !matches!(step, HistoryStep::Selected { .. }) {
                return refusal(Ok(Some(step)));
            }
        }
        refusal(match op {
            0 => session
                .act(Run::fresh(EditCad {
                    batch: CadOps {
                        ops: vec![
                            CadOp::UndoGroup { group: b as u64 },
                            CadOp::InsertPart {
                                scope: None,
                                name: text(&format!("part {at}")),
                                x: 0,
                                y: 0,
                                cost: None,
                                notes: None,
                            },
                        ],
                    },
                }))
                .and_then(Acted::executed)
                .map(|_| None),
            1 => history
                .history()
                .undo(&session.branch_head().unwrap())
                .map(Some),
            2 => match history.history().redo(&session.branch_head().unwrap()) {
                // Another line continues from this head too; the step names
                // the line's own future.
                Ok(HistoryStep::ChoiceRequired(open)) => {
                    assert!(open.contains(&line));
                    history
                        .history()
                        .redo_line(&session.branch_head().unwrap(), line)
                        .map(Some)
                }
                step => step.map(Some),
            },
            3 => {
                let target = self.branches[b];
                // The stranger cannot read main. Supply the watcher's
                // observation so the acting session still filters the offers.
                let observer = if line == MAIN { &self.watcher } else { session };
                let from = observer.branch_head().unwrap();
                let offers = history.history().futures(&from).unwrap();
                if offers.contains(&target) {
                    history.history().redo_line(&from, target).map(Some)
                } else {
                    // The original vector also exercises a checkout at the same
                    // commit without any redo group and an unauthorized checkout.
                    history.history().checkout(target).map(Some)
                }
            }
            5 => history
                .history()
                .bookmark(worth_query_host::BookmarkOp::Create(&name(b)))
                .map(|_| None),
            6 => history
                .history()
                .bookmark(worth_query_host::BookmarkOp::Goto(&name(a))),
            7 => history
                .history()
                .bookmark(worth_query_host::BookmarkOp::Remove(&name(a)))
                .map(|_| None),
            other => panic!("the model has no step {other}"),
        })
    }

    /// Gives every branch and commit the step made the next number.
    fn number(&mut self) {
        let lines = self.watcher.history().lines().unwrap();
        let marks = self.watcher.history().bookmarks().unwrap();
        let lines = lines.iter().map(|line| line.line());
        for branch in lines.chain(marks.iter().map(|mark| mark.pin())) {
            if !self.branches.contains(&branch) {
                self.branches.push(branch);
            }
        }
        for branch in self.live() {
            let head = self
                .watcher
                .pin_at(worth_query_host::PinTarget::Branch(branch))
                .unwrap()
                .commit();
            if !self.commits.contains(&head) {
                self.commits.push(head);
            }
        }
    }

    /// Main and every recorded line.
    fn live(&self) -> Vec<BranchId> {
        let lines = self.watcher.history().lines().unwrap();
        let lines = lines.iter().map(|line| line.line());
        [MAIN].into_iter().chain(lines).collect()
    }

    fn commit(&self, commit: CommitId) -> usize {
        let at = self.commits.iter().position(|seen| *seen == commit);
        at.expect("a commit some step made")
    }

    fn branch(&self, branch: BranchId) -> usize {
        let at = self.branches.iter().position(|seen| *seen == branch);
        at.expect("a branch some step made")
    }

    /// A line's head, and whether it can redo in place.
    fn head(&self, line: BranchId) -> (usize, bool) {
        let history = &self.watcher;
        history.history().checkout(line).unwrap();
        let redoes = history
            .history()
            .futures(&self.watcher.branch_head().unwrap())
            .unwrap()
            .contains(&line);
        let head = self.commit(self.watcher.pin().unwrap().commit());
        // A session standing on a line would keep it from retention.
        history.history().checkout(MAIN).unwrap();
        (head, redoes)
    }

    /// The tree as a row records it. Which commit a redo tip holds is told
    /// by the row that redoes to it; here only whether there is one.
    fn tree(&self) -> Vec<usize> {
        let lines = self.watcher.history().lines().unwrap();
        let (head, redoes) = self.head(MAIN);
        let mut seen = vec![head, usize::from(redoes), lines.len()];
        for line in &lines {
            let (head, redoes) = self.head(line.line());
            let (id, parent) = (self.branch(line.line()), self.branch(line.parent()));
            let forked_at = self.commit(line.forked_at());
            seen.extend([id, parent, head, usize::from(redoes), forked_at]);
        }
        seen.resize(ROW - 6, 0);
        seen
    }
}

#[test]
fn every_step_leaves_the_history_tree_the_lean_model_computes() {
    let numbers = numbers(definition(HISTORY, "historyVector"));
    let rows: Vec<Vec<usize>> = (numbers.chunks(ROW))
        .map(|row| row.iter().map(|n| usize::try_from(*n).unwrap()).collect())
        .collect();
    let mut tree = Tree::open();
    let mut refusals = std::collections::BTreeSet::new();
    for (at, row) in rows.iter().enumerate() {
        let [who, op, a, b, c, answer, ref expected @ ..] = row[..] else {
            panic!("row {at} is short: {row:?}")
        };
        if op != TRUNCATE {
            assert_eq!(
                tree.step(at, who, [op, a, b, c]),
                answer,
                "row {at}: {row:?}"
            );
            refusals.insert(answer);
            tree.number();
        }
        if rows.get(at + 1).is_some_and(|next| next[1] == TRUNCATE) {
            continue;
        }
        let mut expected = expected.to_vec();
        for tip in [1, 6, 11, 16] {
            expected[tip] = expected[tip].min(1);
        }
        assert_eq!(tree.tree(), expected, "row {at}: {row:?}");
    }
    assert_eq!(refusals.len(), 7, "every answer is reached: {refusals:?}");
}
