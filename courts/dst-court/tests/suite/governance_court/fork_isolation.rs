//! C7, sandboxed fork isolation and incarnation binding: an environment
//! fork of a production home holding an uncertain effect stays inert
//! across any sequence of crashes and clean reopens, asking no provider
//! anything about the effect it inherited or the ones it enqueued; and
//! the fork cannot mint an inherited pin or honor production's pin.
//! Even matching live ledgers reject each other's pins.
//! A fork's own effects never take an inherited effect's id.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_authz::FieldPolicy;
use worth_home::{EffectDriver, ForkNote, Home, HomeConfig, MergeOptions};
use worth_id::{HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DriverOutcome, DurabilityPolicy, EffectIntent, EffectPayload, EffectPosture,
    EffectState, ReconcileOutcome, Resolutions, Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{InlineBytes, ManualClock, Timestamp, Value};

use super::super::matrix_run::run_matrix;
use super::super::unbounded_work;

const NOTE: TableId = TableId::new(75);
const TEXT: SchemaAspectId = SchemaAspectId::new(75);
const PRODUCTION: HomeId = HomeId::from_bytes([0xE1; 16]);
const SANDBOX: HomeId = HomeId::from_bytes([0xE2; 16]);

pub const MATRIX: Matrix = Matrix::new(
    "an_environment_fork_stays_inert_and_mints_nothing_production_honors",
    12,
    1,
);

#[test]
fn an_environment_fork_stays_inert_and_mints_nothing_production_honors() {
    run_matrix(&MATRIX, |seed, _, trace| isolate(seed, trace));
}

fn schema() -> Schema {
    Schema::builder()
        .table(NOTE)
        .aspect(AspectDecl::fields(TEXT, NOTE, &[FieldPolicy::Open]))
        .build()
        .expect("the fork schema is valid")
}

fn config(home: HomeId) -> HomeConfig {
    HomeConfig::new(
        home,
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
    )
    .birth_key(crate::suite::birth_key())
}

fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[7])),
        max_sends: None,
    }
}

/// Enqueues effect `operation` on `home`'s main line beside a note.
fn enqueue(home: &Home, operation: u64) -> u64 {
    let (_, receipt) = home
        .act(MAIN, |tx| {
            let note = tx.create(NOTE, 0, ScopeKey::DEFAULT)?;
            tx.put(note, TEXT, vec![Value::Int(operation as i64)])?;
            tx.enqueue_effect(intent(operation));
            Ok(())
        })
        .expect("enqueues");
    receipt.effects()[0]
}

/// Counts every question put to the provider; answers uncertain.
#[derive(Default)]
struct Asked(AtomicUsize);

impl EffectDriver for Asked {
    fn dispatch(&self, _: &worth_home::Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        self.0.fetch_add(1, Ordering::SeqCst);
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &worth_home::Probe<'_>) -> worth_relational::ReconcileOutcome {
        self.0.fetch_add(1, Ordering::SeqCst);
        worth_relational::ReconcileOutcome::StillUncertain
    }
}

fn isolate(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let production = Home::open(RamMedia::new(&RamDisk::new()), schema(), config(PRODUCTION))
        .expect("opens")
        .0;
    let uncertain = enqueue(&production, 1);
    production
        .drive_effects(&Asked::default(), 8)
        .expect("drives");
    assert_eq!(
        production.effect(uncertain).expect("an effect").state(),
        EffectState::Uncertain
    );
    let claimed = enqueue(&production, 2);
    production
        .drive_effects(&Asked::default(), 1)
        .expect("production sends");
    let disk = RamDisk::new();
    let (mut fork, _) = production
        .environment_fork(Arc::new(RamMedia::new(&disk)), config(SANDBOX))
        .expect("forks");
    domain_separated(&production, &fork, claimed);
    let asked = Asked::default();
    let mut enqueued = Vec::new();
    for round in 0..rng.range(1, 4) {
        if rng.chance(1, 2) {
            enqueued.push(enqueue(&fork, 10 + round));
        }
        let crash = rng.chance(1, 2);
        trace.op(
            round as usize,
            format!("{} the fork, reopen", if crash { "crash" } else { "close" }),
        );
        if !crash {
            fork.close().expect("closes");
        }
        drop(fork);
        fork = Home::open(RamMedia::new(&disk), schema(), config(SANDBOX))
            .expect("reopens")
            .0;
        assert_eq!(
            fork.effect_posture().expect("a posture"),
            EffectPosture::Inert,
            "the fork stays inert"
        );
        let report = fork.drive_effects(&asked, 8).expect("drives");
        assert_eq!(
            (report.dispatched, report.reconciled),
            (0, 0),
            "an inert fork dispatches nothing"
        );
        for effect in &enqueued {
            assert_eq!(
                fork.effect(*effect).expect("an effect").state(),
                EffectState::Pending
            );
        }
    }
    assert_eq!(
        asked.0.load(Ordering::SeqCst),
        0,
        "no provider was asked anything"
    );
}

/// An effect the fork enqueues is a new record of its own ledger: it
/// never takes the id of the parent's uncertain effect it inherited, so
/// the fork still holds that effect as uncertain and never sends it.
#[test]
fn an_effect_enqueued_on_a_fork_never_replaces_an_inherited_one() {
    let production = Home::open(RamMedia::new(&RamDisk::new()), schema(), config(PRODUCTION))
        .expect("opens")
        .0;
    let uncertain = enqueue(&production, 1);
    production
        .drive_effects(&Asked::default(), 8)
        .expect("drives");
    let (fork, _) = production
        .environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), config(SANDBOX))
        .expect("forks");
    let own = enqueue(&fork, 10);
    assert_ne!(
        own, uncertain,
        "the fork's first effect took the inherited effect's id"
    );
    let inherited = fork.effect(uncertain).expect("an effect");
    assert_eq!(
        (inherited.state(), inherited.is_dispatchable()),
        (EffectState::Uncertain, false)
    );
    fork.set_effect_posture(EffectPosture::Live)
        .expect("opts in");
    let asked = Asked::default();
    fork.drive_effects(&asked, 8).expect("drives");
    assert_eq!(
        asked.0.load(Ordering::SeqCst),
        1,
        "the fork sends its own effect only"
    );
}

/// A merge proposal sealed on the fork (the previewed plan digest) is not
/// one production honors: a plan is bound to the home that previewed it.
#[test]
fn a_merge_proposal_sealed_on_a_fork_is_refused_by_production() {
    let production = Home::open(RamMedia::new(&RamDisk::new()), schema(), config(PRODUCTION))
        .expect("opens")
        .0;
    let feature = production
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .expect("forks");
    production
        .act(feature, |tx| {
            let note = tx.create(NOTE, 0, ScopeKey::DEFAULT)?;
            tx.put(note, TEXT, vec![Value::Int(1)])
        })
        .expect("the feature lands");
    let (fork, _) = production
        .environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), config(SANDBOX))
        .expect("forks");
    let sealed = fork
        .preview_merge(MAIN, feature, &Resolutions::new(), &unbounded_work())
        .expect("previews")
        .proposal
        .digest();
    let options = MergeOptions {
        expected: Some(sealed),
        ..MergeOptions::default()
    };
    let merged = production.merge_branch(MAIN, feature, &options, None);
    assert!(
        matches!(merged, Err(worth_relational::Error::MergePlanChanged)),
        "production honored a proposal sealed on the fork: {merged:?}"
    );
}

/// The inherited record keeps its id and state but grants no provider authority.
fn domain_separated(production: &Home, fork: &Home, shared: u64) {
    let (home, sandbox) = (production.home_id(), fork.home_id());
    assert_ne!(
        intent(9).key(home),
        intent(9).key(sandbox),
        "one intent, two homes, two keys"
    );
    let held = |home: &Home| home.effect(shared).expect("an effect").state();
    let on_fork = held(fork);
    assert!(matches!(
        fork.effect_pin(shared, &intent(2).key(sandbox)),
        Err(worth_relational::Error::EffectDispatchHeld { effect }) if effect == shared
    ));
    assert!(matches!(
        production.effect_pin(shared, &intent(2).key(sandbox)),
        Err(worth_relational::Error::EffectPinMismatch { effect }) if effect == shared
    ));
    assert_eq!(held(production), EffectState::Uncertain);
    let pin = production
        .effect_pin(shared, &intent(2).key(home))
        .expect("a pin");
    assert!(
        matches!(
            fork.report(pin, ReconcileOutcome::Confirmed),
            Err(worth_relational::Error::EffectPinMismatch { effect }) if effect == shared
        ),
        "the fork honored a production pin"
    );
    assert_eq!(
        held(fork),
        on_fork,
        "nothing production minted moved the fork's effect"
    );
}

/// Only locally originated work can supply a pin. Give two Homes identical
/// live histories so even the effect id, operation and claim count agree.
#[test]
fn a_valid_foreign_pin_cannot_complete_an_identical_live_effect() {
    let sent = |id| {
        let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), config(id))
            .expect("opens")
            .0;
        let effect = enqueue(&home, 2);
        home.drive_effects(&Asked::default(), 1).expect("sends");
        let pin = home
            .effect_pin(effect, &intent(2).key(id))
            .expect("local pin");
        (home, pin)
    };
    let (production, live) = sent(PRODUCTION);
    let (sandbox, other) = sent(SANDBOX);
    assert_eq!(live.effect(), other.effect());
    for (home, pin, local) in [(&production, other, live), (&sandbox, live, other)] {
        let held = home.effect(pin.effect()).expect("held effect");
        assert_eq!(held.state(), EffectState::Uncertain);
        assert!(matches!(
            home.report(pin, ReconcileOutcome::Confirmed),
            Err(worth_relational::Error::EffectPinMismatch { effect }) if effect == pin.effect()
        ));
        assert_eq!(home.effect(pin.effect()).expect("unchanged"), held);
        assert!(matches!(
            home.report(local, ReconcileOutcome::Confirmed),
            Ok(worth_relational::Inbound::Recorded(_))
        ));
    }
}
