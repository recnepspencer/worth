//! C7, sandboxed fork isolation and incarnation binding: an environment
//! fork of a production home holding an uncertain effect stays inert
//! across any sequence of crashes and clean reopens, asking no provider
//! anything about the effect it inherited or the ones it enqueued; and
//! what either home mints (idempotency keys, effect pins, effect claims)
//! is refused by the other, on an effect both ledgers hold under one id.
//! A fork's own effects never take an inherited effect's id.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_authz::FieldPolicy;
use worth_id::{HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    no_note, AspectDecl, DriverOutcome, DurabilityPolicy, EffectClaim, EffectDriver, EffectIntent,
    EffectPayload, EffectPosture, EffectState, Home, HomeConfig, IdempotencyKey, MergeOptions,
    ReconcileOutcome, Resolutions, Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{InlineBytes, ManualClock, Timestamp, Value};

use super::super::matrix_run::run_matrix;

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
}

fn intent(operation: u64) -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation,
        payload: EffectPayload::Inline(InlineBytes::from_array(&[7])),
    }
}

/// Enqueues effect `operation` on `home`'s main line beside a note.
fn enqueue(home: &Home, operation: u64) -> u64 {
    let (_, receipt) = home
        .act(MAIN, |tx| {
            let note = tx.create(NOTE, 0, ScopeKey::new(0))?;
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
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        self.0.fetch_add(1, Ordering::SeqCst);
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        self.0.fetch_add(1, Ordering::SeqCst);
        DriverOutcome::Uncertain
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
    let production_claim = production.claim_effect(claimed).expect("production claims");
    let disk = RamDisk::new();
    let (mut fork, _) = production
        .environment_fork(Arc::new(RamMedia::new(&disk)), config(SANDBOX))
        .expect("forks");
    domain_separated(&production, &fork, (claimed, production_claim));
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
#[ignore = "production defect: an environment fork numbers new effects from its own log, reusing an inherited effect's id and overwriting that record"]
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
#[ignore = "production gap: a merge plan digest names only commits and resolutions, so a fork-minted proposal matches production's plan"]
fn a_merge_proposal_sealed_on_a_fork_is_refused_by_production() {
    let production = Home::open(RamMedia::new(&RamDisk::new()), schema(), config(PRODUCTION))
        .expect("opens")
        .0;
    let feature = production
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .expect("forks");
    production
        .act(feature, |tx| {
            let note = tx.create(NOTE, 0, ScopeKey::new(0))?;
            tx.put(note, TEXT, vec![Value::Int(1)])
        })
        .expect("the feature lands");
    let (fork, _) = production
        .environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), config(SANDBOX))
        .expect("forks");
    let sealed = fork
        .preview_merge(MAIN, feature, &Resolutions::new())
        .expect("previews")
        .digest;
    let options = MergeOptions {
        expected: Some(sealed),
        ..MergeOptions::default()
    };
    let merged = production.merge_branch(MAIN, feature, &options, None);
    assert!(
        merged.is_err(),
        "production honored a proposal sealed on the fork"
    );
}

/// What either home mints is refused by the other, judged on an effect
/// both ledgers hold under one id: claimed on production before the fork.
fn domain_separated(production: &Home, fork: &Home, (shared, claim): (u64, EffectClaim)) {
    let (home, sandbox) = (production.store().home(), fork.store().home());
    assert_ne!(
        intent(9).key(home),
        intent(9).key(sandbox),
        "one intent, two homes, two keys"
    );
    let held = |home: &Home| home.effect(shared).expect("an effect").state();
    let on_fork = held(fork);
    assert!(
        fork.settle_effect(claim, DriverOutcome::Completed).is_err(),
        "the fork honored a production claim"
    );
    let refused = production.complete_effect(
        fork.effect_pin(shared).expect("a pin"),
        ReconcileOutcome::Confirmed,
    );
    assert!(
        refused.is_err(),
        "production honored a fork pin: {refused:?}"
    );
    assert!(
        matches!(held(production), EffectState::InFlight { .. }),
        "a refused pin moved production's effect"
    );
    production
        .settle_effect(claim, DriverOutcome::Accepted)
        .expect("production settles its own claim");
    let pin = production.effect_pin(shared).expect("a pin");
    assert!(
        fork.complete_effect(pin, ReconcileOutcome::Confirmed)
            .is_err(),
        "the fork honored a production pin"
    );
    assert_eq!(
        held(fork),
        on_fork,
        "nothing production minted moved the fork's effect"
    );
}
