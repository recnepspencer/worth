//! Delete a sibling during refresh, after the initial viewer decision.
//! The stale model must clear and rearm the same subscription on every turn.
use super::governed_home::{
    administrator, allow, register, Edit, Gov, Item, HOME, OPEN, ROWS, START,
};
use super::matrix_run::run_matrix;
use dst_court::{Matrix, Rng};
use std::sync::{
    atomic::{AtomicUsize, Ordering::SeqCst},
    Arc, Mutex,
};
use worth_devtools::{DevToolsDock, TransactionTapConfig};
use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{Acted, GrantTarget, Run, Session, MAIN};
use worth_query_open::{Clock, CursorKey, HomeConfig, ManualClock, RamDisk};

type Race = (usize, Box<dyn FnOnce() + Send>);

/// A clock that, armed, runs a racing operation at its `nth` wall reading.
pub(super) struct Interleave {
    time: ManualClock,
    race: Mutex<Option<Race>>,
}

impl Interleave {
    pub(super) fn starting(at: Timestamp) -> Arc<Self> {
        Arc::new(Self {
            time: ManualClock::new(at),
            race: Mutex::default(),
        })
    }

    pub(super) fn arm(&self, nth: usize, race: impl FnOnce() + Send + 'static) {
        *self.race.lock().expect("race") = Some((nth, Box::new(race)));
    }
}

impl Clock for Interleave {
    fn monotonic(&self) -> worth_value::MonotonicInstant {
        self.time.monotonic()
    }
    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        let due = {
            let mut race = self.race.lock().expect("race");
            match race.as_mut() {
                Some((0, _)) => race.take(),
                Some((remaining, _)) => {
                    *remaining -= 1;
                    None
                }
                None => None,
            }
        };
        if let Some((_, run)) = due {
            run();
        }
        self.time.wall()
    }
}

fn publish(s: &Session<Gov>, amount: i64) {
    s.act(Run::fresh(s.principal(), Edit {}), |w, _| {
        w.insert(Item { amount, cost: 1 })
    })
    .and_then(Acted::executed)
    .expect("commit");
}

#[test]
fn dock_interleavings_rearm_on_sibling_loss_and_detach_on_revocation() {
    run_matrix(
        &Matrix::new("dock_interleavings", 8, 12),
        |seed, steps, trace| {
            let mut rng = Rng::new(seed);
            let clock = Interleave::starting(Timestamp::from_unix_micros(START));
            let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([8; 32]))
                .birth_key(crate::suite::birth_key());
            let home = super::governed_home::configured(&RamDisk::new(), config);
            let admin = administrator(&home, MAIN);
            let main = GrantTarget::Branch(MAIN);
            allow(&home, "delete", admin, &[Ability::Delete], main);
            let writer = home.session(admin).expect("writer");
            let reader = register(&home, "viewer");
            let enter = || {
                allow(
                    &home,
                    "view",
                    reader,
                    &[Ability::Enter, Ability::Read],
                    main,
                )
            };
            enter();
            allow(&home, "rows", reader, ROWS, GrantTarget::Scope(OPEN));
            let viewer = home.session(reader).expect("viewer");
            let wakes = Arc::new(AtomicUsize::default());
            let counter = wakes.clone();
            let mut dock = DevToolsDock::attach(&home, TransactionTapConfig::new(), move || {
                counter.fetch_add(1, SeqCst);
            })
            .expect("attach");
            publish(&writer, 0);
            assert!(dock.refresh(&viewer).expect("initial refresh"));
            for step in 0..steps {
                let name = format!("sibling-{step}");
                let sibling = writer.branches().create(&name).expect("create");
                let other = home.session(admin).expect("sibling writer");
                other.branches().switch(sibling).expect("switch");
                for n in 0..=rng.index(3) {
                    publish(&other, n as i64);
                }
                other.branches().switch(MAIN).expect("return");
                // The old third sample reopened the listed sibling. Now
                // each inspection samples once and the third opens the
                // change cursor's view, before polling under the live lock.
                trace.op(step, format!("delete {name} during refresh"));
                let expected = [(name.clone(), sibling)];
                clock.arm(2, move || {
                    other.branches().delete(&name).expect("delete sibling");
                });
                let revision = worth_query_ops::OpsHome::new(&home)
                    .inspection_revision(&viewer)
                    .expect("catalog");
                assert_eq!(revision.catalog, expected);
                dock.invalidate();
                let before = wakes.load(SeqCst);
                let result = dock.refresh(&viewer);
                assert!(clock.race.lock().expect("race").is_none());
                assert!(
                    matches!(&result, Err(worth_devtools::Error::Host(e)) if matches!(**e, ref e if e.code() == "HOST_SNAPSHOT_STALE")),
                    "{result:?}"
                );
                assert!(dock.model().view.is_none() && dock.model().health.is_none());
                assert_eq!(
                    worth_query_ops::OpsHome::new(&home)
                        .census()
                        .expect("attached")
                        .live_subscriptions,
                    1
                );
                assert!(wakes.load(SeqCst) > before, "stale refresh scheduled retry");
                assert!(worth_query_ops::OpsHome::new(&home)
                    .inspection_revision(&viewer)
                    .expect("visible")
                    .catalog
                    .is_empty());
                if rng.chance(1, 3) && step + 1 < steps {
                    continue;
                }
                let before = wakes.load(SeqCst);
                publish(&writer, step as i64 + 1);
                assert!(wakes.load(SeqCst) > before, "live stream still attached");
                assert!(dock.refresh(&viewer).expect("retry"));
                let model = dock.model().view.as_ref().expect("visible again");
                assert!(model.branches.is_empty());
                assert_eq!(
                    model.history[0].commit,
                    writer.pin().expect("head").commit()
                );
                assert!(!dock.refresh(&viewer).expect("idle"));
            }
            home.govern(|tx| tx.revoke(main, worth_query_host::grant_named(b"view")))
                .map(|_| ())
                .expect("revoke viewer");
            let refusal = dock.refresh(&viewer);
            assert!(
                matches!(refusal, Err(worth_devtools::Error::Host(e)) if matches!(*e, ref e if e.category() == worth_query_host::ErrorKind::Unauthorized))
            );
            assert!(dock.model().view.is_none() && dock.model().health.is_none());
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .census()
                    .expect("detached")
                    .live_subscriptions,
                0
            );
            let before = wakes.load(SeqCst);
            enter();
            publish(&writer, 100);
            assert_eq!(wakes.load(SeqCst), before, "revocation released the stream");
        },
    );
}

/// Siblings come and go on another thread. Whatever root the viewer pins,
/// its own branch stays open, so no publication may refuse the catalog.
#[test]
fn a_sibling_storm_never_refuses_the_viewers_own_branch() {
    let time = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
    let config =
        HomeConfig::new(HOME, time, CursorKey::new([8; 32])).birth_key(crate::suite::birth_key());
    let home = super::governed_home::configured(&RamDisk::new(), config);
    let admin = administrator(&home, MAIN);
    let main = GrantTarget::Branch(MAIN);
    allow(&home, "delete", admin, &[Ability::Delete], main);
    let writer = home.session(admin).expect("writer");
    let other = home.session(admin).expect("sibling writer");
    let viewer = home.session(admin).expect("viewer");
    std::thread::scope(|scope| {
        let storm = scope.spawn(move || {
            for step in 0..200 {
                let name = format!("sibling-{step}");
                let sibling = writer.branches().create(&name).expect("create");
                other.branches().switch(sibling).expect("switch");
                publish(&other, step);
                other.branches().switch(MAIN).expect("return");
                publish(&writer, step);
                writer.branches().delete(&name).expect("delete");
            }
        });
        while !storm.is_finished() {
            let seen = worth_query_ops::OpsHome::new(&home)
                .inspection_revision(&viewer)
                .expect("own branch");
            assert!(seen.catalog.len() <= 1, "one sibling lives at a time");
        }
        storm.join().expect("storm");
    });
    let last = worth_query_ops::OpsHome::new(&home)
        .inspection_revision(&viewer)
        .expect("calm");
    assert!(last.catalog.is_empty());
}
