//! Alice lands a merge or a gesture while Bob holds rows on `main` she may
//! not see, then takes the landing back and puts it on again every way
//! there is. Her landing stamped his rows with its clock and changed none
//! of them, so each movement must answer as it does with no hidden row,
//! and leave his rows exactly as he last wrote them, also once the home
//! was reopened from its log or from a checkpoint.
use super::gesture_interleavings::{
    amount, hidden, insert, manual, merge, office_on, set, team, Change, Office,
};
use super::program::Ledger;
use super::run_matrix;
use dst_court::{Matrix, Rng};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, BranchId, CommitId, Error, HistoryStep, Home, Receipt, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::RamDisk;
use worth_query_ops::OpsSessionBranchesExt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Landing {
    Merge,
    Adoption,
}

/// What the home went through since the last movement.
#[derive(Clone, Copy, Debug)]
enum Since {
    Nothing,
    Reopened,
    Checkpointed,
}

struct Landed {
    disk: RamDisk,
    home: Home<Office>,
    alice: Session<Office>,
    bob: Session<Office>,
    feature: BranchId,
    /// Forked from `main` before either side wrote anything.
    early: BranchId,
    /// 10 before the landing and 20 after it.
    shared: EntityRef<Ledger>,
    /// Absent before the landing and 30 after it.
    arrived: EntityRef<Ledger>,
    private: Vec<(EntityRef<Ledger>, i64)>,
}

fn commit(receipt: Result<Receipt, Error>) -> CommitId {
    receipt.expect("lands").commit().expect("a commit")
}

fn head(session: &Session<Office>) -> CommitId {
    session.pin().expect("pin").commit()
}

fn land(landing: Landing, count: usize) -> Landed {
    let disk = RamDisk::new();
    let home = office_on(&disk, &manual());
    let alice = team(&home, "writer", false);
    let bob = team(&home, "custodian", true);
    let shared = insert(&alice, false, 10);
    let early = alice.branches().create("early").expect("fork");
    let feature = alice.branches().create("feature").expect("fork");
    let gesture = alice.begin_gesture().expect("gesture");
    let arrived = match landing {
        Landing::Merge => {
            let named = home.session(alice.principal()).expect("named");
            named.branches().switch(feature).expect("feature");
            set(&named, shared, 20);
            insert(&named, false, 30)
        }
        Landing::Adoption => {
            gesture
                .act(Run::fresh(alice.principal(), Change {}), |w, _| {
                    w.set(shared, Ledger::AMOUNT, 20)?;
                    w.insert(Ledger { amount: 30 })
                })
                .and_then(Acted::executed)
                .expect("gesture edits")
                .0
        }
    };
    // A visible row lands too, so the histories part in both twins.
    insert(&alice, false, 40);
    let private = (hidden(&bob, count).into_iter())
        .map(|row| (row, amount(&bob, row)))
        .collect();
    match landing {
        Landing::Merge => merge(&alice, feature),
        Landing::Adoption => drop(commit(gesture.adopt(None))),
    }
    Landed {
        disk,
        home,
        alice,
        bob,
        feature,
        early,
        shared,
        arrived,
        private,
    }
}

impl Landed {
    fn after(self, since: Since) -> Self {
        match since {
            Since::Nothing => return self,
            Since::Reopened => {}
            Since::Checkpointed => drop(
                worth_query_ops::OpsHome::new(&self.home)
                    .checkpoint()
                    .expect("checkpoint"),
            ),
        }
        let (alice, bob) = (self.alice.principal(), self.bob.principal());
        drop((self.alice, self.bob));
        self.home.close().expect("close");
        drop(self.home);
        let home = office_on(&self.disk, &manual());
        let alice = home.session(alice).expect("writer");
        let bob = home.session(bob).expect("custodian");
        Self {
            home,
            alice,
            bob,
            ..self
        }
    }

    /// Alice sees the landing or its absence, and Bob his rows as he left
    /// them, under the head she moved to.
    fn holds(&self, applied: bool) {
        assert_eq!(amount(&self.alice, self.shared), [10, 20][applied as usize]);
        let view = self.alice.pin().expect("pin");
        assert_eq!(view.exists(self.arrived).expect("row"), applied);
        for &(row, value) in &self.private {
            assert!(!view.exists(row).expect("hidden"));
            assert_eq!(amount(&self.bob, row), value);
        }
    }

    fn undo(&self) {
        let step = self
            .alice
            .history()
            .undo(&self.alice.branch_head().expect("observe history head"));
        assert!(
            matches!(step, Ok(HistoryStep::Moved { selected: true, .. })),
            "{step:?}"
        );
    }

    /// Bob edits one of his rows and deletes another while the landing is
    /// off, so putting it back must not weigh what either held before.
    fn bob_moves_on(&mut self) {
        let Some((row, value)) = self.private.first_mut() else {
            return;
        };
        *value += 1;
        set(&self.bob, *row, *value);
        if self.private.len() > 1 {
            let (gone, _) = self.private.pop().expect("a second row");
            let who = self.bob.principal();
            (self.bob)
                .act(Run::fresh(who, Change {}), |w, _| w.delete(gone))
                .and_then(Acted::executed)
                .expect("private delete");
        }
    }

    fn reapply(&self, landing: CommitId) {
        commit(self.alice.branches().reapply_undone_merge(landing));
    }

    /// The landing's own change, and none of `main`'s, on another branch.
    fn pick_elsewhere(&self) {
        let landing = head(&self.alice);
        for (session, reads) in [(&self.alice, true), (&self.bob, false)] {
            session.branches().switch(self.early).expect("early");
            if reads {
                commit(session.branches().cherry_pick(landing));
            }
            assert_eq!(amount(session, self.shared), 20);
            assert_eq!(amount(session, self.arrived), 30);
            let view = session.pin().expect("early view");
            for (row, _) in &self.private {
                assert!(!view.exists(*row).expect("never landed here"));
            }
            session.branches().switch(MAIN).expect("main");
        }
    }
}

fn rewinds(landing: Landing, count: usize, steps: &[(bool, bool, Since)]) {
    let mut world = land(landing, count);
    world.holds(true);
    world.pick_elsewhere();
    for &(undo, again, since) in steps {
        world = world.after(since);
        let standing = head(&world.alice);
        if undo {
            world.undo();
        } else {
            commit(world.alice.branches().revert_commit(standing));
        }
        world = world.after(since);
        world.holds(false);
        // Only a merge can be joined again. A kept line redoes in place,
        // and a revert is itself undone.
        match (undo, again && landing == Landing::Merge) {
            (true, true) => world.reapply(standing),
            (true, false) => {
                let observed = world.alice.branch_head().expect("rewound head");
                let choices = world
                    .alice
                    .history()
                    .futures(&observed)
                    .expect("redo choices");
                assert!(choices.contains(&MAIN), "in-place redo");
                let redone = world
                    .alice
                    .history()
                    .redo_line(&observed, MAIN)
                    .expect("redo");
                assert_eq!(
                    world
                        .alice
                        .branch_head()
                        .expect("observe history head")
                        .head(),
                    standing
                );
                assert_eq!(
                    redone,
                    HistoryStep::Moved {
                        line: MAIN,
                        selected: true,
                        head: world.alice.branch_head().expect("observe history head")
                    }
                );
            }
            (false, true) => {
                world.bob_moves_on();
                world.reapply(standing);
            }
            (false, false) => world.undo(),
        }
        world.holds(true);
    }
    if landing == Landing::Merge {
        // The join that put it back still orders what either side does next.
        let named = world.home.session(world.alice.principal()).expect("named");
        named.branches().switch(world.feature).expect("feature");
        set(&named, world.shared, 77);
        merge(&world.alice, world.feature);
        assert_eq!(amount(&world.alice, world.shared), 77);
    }
}

#[test]
fn taking_a_landing_back_never_charges_the_hidden_rows_it_passed_over() {
    run_matrix(
        &Matrix::new("landing_rewinds", 6, 4),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            // Every pair of ways off and on again, in a seeded order.
            let first = rng.index(4);
            let since = [Since::Nothing, Since::Reopened, Since::Checkpointed];
            let plan: Vec<_> = (0..steps)
                .map(|step| ((step + first) % 4, since[(step + rng.index(3)) % 3]))
                .map(|(way, since)| (way & 1 == 0, way & 2 == 0, since))
                .collect();
            for landing in [Landing::Merge, Landing::Adoption] {
                let count = 2 + rng.index(5);
                trace.op(0, format!("{landing:?}, hidden={count}, {plan:?}"));
                rewinds(landing, 0, &plan);
                rewinds(landing, count, &plan);
            }
        },
    );
}

/// What a landing did write is charged whichever way it is taken back.
#[test]
fn taking_a_landing_back_still_needs_every_row_it_wrote() {
    let home = office_on(&RamDisk::new(), &manual());
    let alice = team(&home, "writer", false);
    let bob = team(&home, "custodian", true);
    insert(&alice, false, 10);
    let feature = bob.branches().create("feature").expect("fork");
    let named = home.session(bob.principal()).expect("named");
    named.branches().switch(feature).expect("feature");
    let private = insert(&named, true, 1);
    insert(&alice, false, 20);
    merge(&bob, feature);
    let landing = head(&bob);
    let refused = |result: Result<(), Error>| match result {
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized => {}
        other => panic!("a merge carrying a hidden row: {other:?}"),
    };
    refused(
        alice
            .history()
            .undo(&alice.branch_head().expect("observe history head"))
            .map(drop),
    );
    refused(alice.branches().revert_commit(landing).map(drop));
    bob.history()
        .undo(&bob.branch_head().expect("observe history head"))
        .expect("its author may undo it");
    refused(
        alice
            .history()
            .redo(&alice.branch_head().expect("observe history head"))
            .map(drop),
    );
    refused(alice.branches().reapply_undone_merge(landing).map(drop));
    bob.history()
        .redo(&bob.branch_head().expect("observe history head"))
        .expect("or redo it");
    assert_eq!(amount(&bob, private), 1);
    assert_eq!(head(&bob), landing);
}
