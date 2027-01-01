//! Every other way a branch's head moves.

use dst_court::Trace;
use worth_home::{DeleteNote, ForkNote, MergeOptions, ReplayActor};
use worth_id::BranchId;
use worth_relational::{ConflictKind, DurabilityPolicy, Error, ProducerDefect, Side, MAIN};

use super::super::unbounded_work;
use super::edits::write_all;
use super::world::World;

const BRANCHES: usize = 5;

/// How a merge ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Merged {
    Nothing,
    Refused,
    FastForward,
    ThreeWay,
}

impl World {
    pub(super) fn fork(&mut self, from: BranchId, step: usize, trace: &mut Trace) {
        if self.branches().len() >= BRANCHES {
            return self.delete(step, trace);
        }
        trace.op(step, format_args!("fork {from:?}"));
        let durable = DurabilityPolicy::PowerLossDurable;
        if let Some(fork) = self.must(|home| home.fork(from, durable, ForkNote::None)) {
            trace.note(format_args!("made {fork:?}"));
            self.check(fork);
        }
    }

    /// A branch to merge from, history lines included.
    fn source(&mut self, into: BranchId) -> Option<BranchId> {
        let mut branches = self.branches();
        branches.retain(|branch| *branch != into);
        self.rng.pick(&branches).copied()
    }

    fn side(&mut self) -> Side {
        if self.rng.chance(1, 2) {
            Side::Source
        } else {
            Side::Target
        }
    }

    /// Merges with every conflict it shows settled by a drawn side.
    fn merge(&mut self, into: BranchId, from: BranchId, trace: &mut Trace) -> Option<Merged> {
        let mut options = MergeOptions::default();
        let mut choices = 0;
        // One side for every conflict, or a side for each. Sides chosen
        // apart can keep half a cell or half a link, which is refused.
        let whole = self.rng.chance(1, 2).then(|| self.side());
        let mut apart = whole.is_none();
        // A choice may uncover a conflict the preview before it could not
        // show; a broken law is shown too, and no choice settles it.
        let shown = loop {
            let shown = self.run(|home| {
                home.preview_merge(into, from, &options.resolutions, &unbounded_work())
            })?;
            let open = shown
                .as_ref()
                .map_or(&[][..], |preview| &preview.conflicts[..]);
            let open: Vec<_> = (open.iter())
                .filter(|conflict| conflict.kind() != ConflictKind::Law)
                .collect();
            if open.is_empty() {
                break shown;
            }
            for conflict in open {
                let before = options.resolutions.clone();
                let side = whole.unwrap_or_else(|| self.side());
                options.resolutions.choose(conflict, side);
                if options.resolutions == before {
                    // A link to an entity the merge deletes can only go.
                    let other = if side == Side::Source {
                        Side::Target
                    } else {
                        Side::Source
                    };
                    options.resolutions.choose(conflict, other);
                    apart = true;
                }
                choices += 1;
                assert!(choices < 1_000, "{conflict:?} outlives either choice");
            }
        };
        let before = self.must(|home| home.branch(into))?.head();
        let merged = self.run(|home| home.merge_branch(into, from, &options, None))?;
        let ended = match (shown, merged) {
            (Ok(preview), Ok(_)) if preview.up_to_date => Merged::Nothing,
            (Ok(preview), Ok(_)) if preview.fast_forward => Merged::FastForward,
            (Ok(_), Ok(_)) => Merged::ThreeWay,
            (_, Err(Error::Law { .. })) => Merged::Refused,
            // Resolving row and edge conflicts can separate a live target from
            // its class. Preview and publication must refuse the same reader.
            (
                preview,
                Err(Error::ProducerDefect {
                    subject,
                    defect: ProducerDefect::OutsideClass,
                    ..
                }),
            ) => {
                assert!(choices > 0);
                assert!(matches!(
                    preview,
                    Err(Error::ProducerDefect {
                        subject: reader,
                        defect: ProducerDefect::OutsideClass,
                        ..
                    }) if reader == subject
                ));
                assert_eq!(self.must(|home| home.branch(into))?.head(), before);
                Merged::Refused
            }
            (
                _,
                Err(
                    Error::DanglingReference { .. }
                    | Error::UnknownEntity(_)
                    | Error::ProducerDefect { .. },
                ),
            ) if apart && choices > 1 => Merged::Refused,
            (_, Err(error)) => {
                panic!("{from:?} into {into:?}, {choices} choices of {whole:?}: {error:?}")
            }
            (Err(error), Ok(_)) => panic!("only the preview refused: {error:?}"),
        };
        trace.note(format_args!(
            "{ended:?} after {choices} choices of {whole:?}"
        ));
        match ended {
            Merged::Nothing => {}
            Merged::Refused => self.coverage.note("merge refused"),
            Merged::FastForward => self.coverage.note("fast-forward"),
            Merged::ThreeWay => {
                self.coverage.note("three-way merge");
                if choices > 0 {
                    self.coverage.note("merge settled by choices");
                }
                let head = self.must(|home| home.branch(into))?.head();
                self.merges.push((into, head));
            }
        }
        self.check(into);
        Some(ended)
    }

    pub(super) fn merge_any(&mut self, into: BranchId, step: usize, trace: &mut Trace) {
        if let Some(from) = self.source(into) {
            trace.op(step, format_args!("merge {from:?} into {into:?}"));
            self.merge(into, from, trace);
        }
    }

    /// Each of two branches takes the other as it stood before, both go on,
    /// and one merges the other over the two bases that leaves.
    pub(super) fn criss_cross(&mut self, left: BranchId, step: usize, trace: &mut Trace) {
        let others = |world: &Self| {
            let mut branches = world.branches();
            branches.retain(|branch| *branch != left && !world.lines.contains(branch));
            branches
        };
        let Some(right) = self.rng.pick(&others(self)).copied() else {
            return self.fork(left, step, trace);
        };
        trace.op(step, format_args!("criss-cross {left:?} and {right:?}"));
        let crossed = self.cross(left, right, (step, trace));
        if crossed == Some(Merged::ThreeWay) {
            self.coverage.note("criss-cross merge");
        }
    }

    fn cross(
        &mut self,
        left: BranchId,
        right: BranchId,
        (step, trace): (usize, &mut Trace),
    ) -> Option<Merged> {
        self.commit(left, step, trace);
        self.commit(right, step, trace);
        let durable = DurabilityPolicy::PowerLossDurable;
        let before = self.must(|home| home.fork(left, durable, ForkNote::None))?;
        let first = self.merge(left, right, trace)?;
        let second = self.merge(right, before, trace)?;
        self.must(|home| home.delete_branch(before, None, DeleteNote::None))?;
        self.commit(left, step, trace);
        self.commit(right, step, trace);
        let last = self.merge(left, right, trace)?;
        // Either merge may have had nothing to do.
        ([first, second] == [Merged::ThreeWay; 2]).then_some(last)
    }

    /// Picks or reverts any commit the run has seen.
    pub(super) fn replay(
        &mut self,
        branch: BranchId,
        reverting: bool,
        step: usize,
        trace: &mut Trace,
    ) {
        let Some(&commit) = self.rng.pick(&self.commits) else {
            return;
        };
        let name = if reverting { "revert" } else { "pick" };
        trace.op(step, format_args!("{name} {commit} on {branch:?}"));
        let result = self.run(|home| {
            if reverting {
                home.revert_commit(branch, commit, ReplayActor::System, None)
            } else {
                home.cherry_pick(branch, commit, ReplayActor::System, None)
            }
        });
        self.replayed(name, result, trace);
    }

    fn replayed<T>(
        &mut self,
        name: &'static str,
        result: Option<Result<T, Error>>,
        trace: &mut Trace,
    ) {
        match result {
            None => {}
            Some(Ok(_)) => self.coverage.note(name),
            // The last branch to hold the commit may be gone.
            Some(Err(
                Error::MergeConflicts { .. } | Error::Law { .. } | Error::UnknownCommit(_),
            )) => {
                trace.note("refused");
            }
            Some(Err(error)) => panic!("{name}: {error:?}"),
        }
    }

    /// Takes a merge back, and then again.
    pub(super) fn reapply(&mut self, step: usize, trace: &mut Trace) {
        let Some(&(branch, merge)) = self.rng.pick(&self.merges) else {
            return;
        };
        if !self.branches().contains(&branch) {
            return;
        }
        trace.op(
            step,
            format_args!("revert {merge} on {branch:?}, then reapply it"),
        );
        let back = self.run(|home| home.revert_commit(branch, merge, ReplayActor::System, None));
        self.replayed("merge reverted", back, trace);
        self.check(branch);
        let again =
            self.run(|home| home.reapply_undone_merge(branch, merge, ReplayActor::System, None));
        self.replayed("merge reapplied", again, trace);
        self.check(branch);
    }

    /// One to three commits on a gesture, adopted as one or dropped.
    pub(super) fn gesture(&mut self, parent: BranchId, step: usize, trace: &mut Trace) {
        trace.op(step, format_args!("gesture over {parent:?}"));
        let Some(gesture) = self.must(|home| home.begin_gesture(parent, None)) else {
            return;
        };
        for _ in 0..self.rng.range(1, 3) {
            let on = if self.rng.chance(1, 5) {
                parent
            } else {
                gesture
            };
            let Some(inputs) = self.inputs(on) else {
                return;
            };
            let edits = self.draw(&inputs);
            trace.note(format_args!("commit on {on:?}: {edits:?}"));
            if self
                .must(|home| home.act(on, |tx| write_all(tx, &edits)).map(drop))
                .is_none()
            {
                return;
            }
            self.check(on);
        }
        let adopted = if self.rng.chance(1, 5) {
            None
        } else {
            let Some(adopted) =
                self.run(|home| home.adopt_gesture(gesture, ReplayActor::System, None))
            else {
                return;
            };
            Some(adopted)
        };
        match adopted {
            Some(Ok(_)) => self.coverage.note("gesture adopted"),
            None | Some(Err(Error::MergeConflicts { .. } | Error::Law { .. })) => {
                self.must(|home| home.cancel_gesture(gesture).map(drop));
            }
            Some(Err(error)) => panic!("adopting {gesture:?}: {error:?}"),
        }
    }

    pub(super) fn undo(&mut self, branch: BranchId, step: usize, trace: &mut Trace) {
        let keeping = self.lines.len() < 2 && self.rng.chance(1, 3);
        trace.op(step, format_args!("undo {branch:?}, keeping: {keeping}"));
        let undone = self.run(|home| {
            if keeping {
                home.undo_keeping(
                    &home.branch_head(branch).expect("observe history head"),
                    None,
                )
                .map(|(_, line)| line)
            } else {
                home.undo(
                    &home.branch_head(branch).expect("observe history head"),
                    None,
                )
                .map(|_| None)
            }
        });
        match undone {
            None | Some(Err(Error::NothingToUndo)) => {}
            Some(Ok(None)) => self.coverage.note("undo"),
            Some(Ok(Some(line))) => {
                self.coverage.note("undo keeping its line");
                if !self.lines.contains(&line) {
                    self.lines.push(line);
                }
                self.check(line);
            }
            Some(Err(error)) => panic!("undo: {error:?}"),
        }
    }

    pub(super) fn redo(&mut self, branch: BranchId, step: usize, trace: &mut Trace) {
        trace.op(step, format_args!("redo {branch:?}"));
        match self.run(|home| {
            home.branch_head(branch)
                .and_then(|head| home.redo(&head, &head, None))
        }) {
            None | Some(Err(Error::NothingToRedo)) => {}
            Some(Ok(_)) => self.coverage.note("redo"),
            Some(Err(error)) => panic!("redo: {error:?}"),
        }
    }

    /// Drops a branch, or a kept line, and looks at what is left.
    pub(super) fn delete(&mut self, step: usize, trace: &mut Trace) {
        let mut branches = self.branches();
        branches.retain(|branch| *branch != MAIN);
        let Some(&branch) = self.rng.pick(&branches) else {
            return;
        };
        trace.op(step, format_args!("delete {branch:?}"));
        let line = self.lines.contains(&branch);
        let gone = self.must(|home| {
            if line {
                home.retire_history_line(branch, 0).map(drop)
            } else {
                home.delete_branch(branch, None, DeleteNote::None).map(drop)
            }
        });
        if gone.is_some() {
            self.coverage.note("branch deleted");
        }
        for left in self.branches() {
            self.check(left);
        }
        let left = self.branches();
        self.lines.retain(|line| left.contains(line));
    }
}
