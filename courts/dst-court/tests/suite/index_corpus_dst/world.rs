//! The two homes, what each step does to them, and the check it ends in.

use std::collections::BTreeSet;

use dst_court::{Rng, Trace};
use worth_id::EntityId;
use worth_relational::MAIN;

use super::model::{opening, Edit, Model, Pool};
use super::oracle::{scan, Answers, Questions, Scan};
use super::twin::{Crash, Twin};
use super::{ASPECTS, AUDITOR, TENANT};
use crate::suite::coverage::Coverage;

pub(super) struct World {
    pub(super) coverage: Coverage,
    rng: Rng,
    shared: Pool,
    hidden: Pool,
    twins: [Twin; 2],
}

impl World {
    pub(super) fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let denied = rng.chance(1, 2);
        let hidden = Pool::hidden(denied);
        let mut rules = opening();
        if denied {
            rules.extend(hidden.denials());
        }
        let twins = [(); 2].map(|()| {
            let mut twin = Twin::new(rng.split());
            twin.commit(&rules);
            twin
        });
        Self {
            coverage: Coverage::default(),
            rng,
            shared: Pool::shared(),
            hidden,
            twins,
        }
    }

    pub(super) fn step(&mut self, step: usize, trace: &mut Trace) {
        let at = self.rng.index(2);
        match self.rng.weighted(&[20, 6, 2, 1, 1]) {
            0 => self.commit(step, trace),
            1 => {
                let edits = self.draw_hidden(at);
                trace.op(step, format_args!("twin {at} alone: {edits:?}"));
                self.coverage.note("a hidden edit of its own");
                self.land(at, &edits);
            }
            2 => {
                trace.op(step, format_args!("checkpoint twin {at}"));
                self.coverage.note("checkpoint");
                self.twins[at].ask(|home| home.checkpoint().map(drop));
            }
            3 => {
                trace.op(step, format_args!("restart twin {at}"));
                self.coverage.note("restart");
                self.twins[at].reopen();
            }
            _ => {
                trace.op(step, format_args!("power loss in twin {at}"));
                self.coverage.note("power loss");
                self.twins[at].lose_power();
            }
        }
        self.check(trace);
    }

    /// The same edits of shared rows in both homes, in either with hidden
    /// edits of its own in the same commit.
    fn commit(&mut self, step: usize, trace: &mut Trace) {
        // The twins hold the same shared rows, so either may be drawn from.
        let mut model = self.twins[0].model.clone();
        let mut shared = Vec::new();
        for _ in 0..self.rng.range(1, 4) {
            let edit = self.shared.draw(&mut self.rng, &model);
            let before = model.clone();
            model.apply(&edit);
            self.note_edit(&before, &edit, &model);
            shared.push(edit);
        }
        trace.op(step, format_args!("{shared:?}"));
        for at in 0..2 {
            let mut edits = shared.clone();
            if self.rng.chance(1, 3) {
                let hidden = self.draw_hidden(at);
                trace.note(format_args!("with, in twin {at}: {hidden:?}"));
                self.coverage.note("a hidden edit in a shared commit");
                let place = self.rng.index(edits.len() + 1);
                edits.splice(place..place, hidden);
            }
            self.land(at, &edits);
        }
    }

    fn draw_hidden(&mut self, at: usize) -> Vec<Edit> {
        let mut model = self.twins[at].model.clone();
        (0..self.rng.range(1, 3))
            .map(|_| {
                let edit = self.hidden.draw(&mut self.rng, &model);
                model.apply(&edit);
                edit
            })
            .collect()
    }

    fn land(&mut self, at: usize, edits: &[Edit]) {
        for crash in self.twins[at].commit(edits) {
            self.coverage.note(match crash {
                Crash::Before => "a crash before the commit",
                Crash::After => "a crash after the commit",
            });
        }
    }

    fn note_edit(&mut self, before: &Model, edit: &Edit, after: &Model) {
        let (shows, hides) = match edit {
            Edit::Insert(..) => return self.coverage.note("insert"),
            Edit::Put(..) => return self.coverage.note("rewrite"),
            Edit::Remove(..) => return self.coverage.note("removal"),
            Edit::Delete(_) => return self.coverage.note("delete"),
            Edit::Move(entity, scope) => {
                let row = &before.rows[entity];
                if row.scope != *scope {
                    self.coverage.note(if row.cluster == scope.get() {
                        "a move within a cluster"
                    } else {
                        "a move between clusters"
                    });
                }
                ("a move that shows a row", "a move that hides a row")
            }
            Edit::Rule(..) => ("a grant that shows rows", "a grant that hides rows"),
        };
        for entity in after.rows.keys() {
            match [before, after].map(|model| model.sees(TENANT, *entity)) {
                [false, true] => self.coverage.note(shows),
                [true, false] => self.coverage.note(hides),
                _ => {}
            }
        }
    }

    /// Each index answers what a scan of its home gives, and the tenant
    /// cannot tell the homes apart.
    fn check(&mut self, trace: &mut Trace) {
        let questions = Questions::draw(&mut self.rng);
        trace.note(format_args!("{questions:?}"));
        let [(left, answered), (right, also_answered)] = [0, 1].map(|at| {
            let (_, whole) = self.read(at, AUDITOR, &questions);
            let (scanned, answers) = self.read(at, TENANT, &questions);
            self.note_hidden(at, &whole, &answers);
            (scanned, answers)
        });
        assert_eq!(left, right, "the tenant scans one home unlike the other");
        assert_eq!(answered, also_answered, "hidden rows moved an answer");
        if (answered.ranked.windows(2)).any(|pair| pair[0].1 == pair[1].1) {
            self.coverage.note("equal scores");
        }
    }

    fn read(&mut self, at: usize, principal: EntityId, questions: &Questions) -> (Scan, Answers) {
        let twin = &mut self.twins[at];
        let (scanned, answers) = twin.ask(|home| {
            let view = home.view(MAIN, principal, None)?;
            Ok((scan(&view)?, questions.ask(&view)?))
        });
        for aspect in ASPECTS {
            let visible = twin.model.visible(principal, aspect);
            let shown = &scanned[&aspect];
            assert_eq!(
                *shown, visible,
                "{principal:?} scans {aspect:?} in twin {at}"
            );
        }
        questions.check(&scanned, &answers);
        (scanned, answers)
    }

    /// Whether hidden rows stood where a leak of them would have shown.
    fn note_hidden(&mut self, at: usize, whole: &Answers, answers: &Answers) {
        let model = &self.twins[at].model;
        let (seen, unseen): (Vec<_>, Vec<_>) =
            (model.rows.iter()).partition(|(entity, _)| model.sees(TENANT, **entity));
        let seen: BTreeSet<_> = seen.iter().map(|(_, row)| row.scope).collect();
        if unseen.iter().any(|(_, row)| seen.contains(&row.scope)) {
            self.coverage.note("a hidden row among visible ones");
        }
        if (answers.ranked.iter()).any(|row| !whole.ranked.contains(row)) {
            self.coverage.note("a ranking the hidden rows would move");
        }
    }
}
