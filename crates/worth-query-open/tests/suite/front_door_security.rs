//! Exercise each public operation against closing, denial and hidden rows.
use worth_query_ops::{OpsSessionExt, PinnedSnapshotOpsExt};
mod operations;
use operations::FrontDoorOp;
use std::time::Duration;

use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{
    reveal_intent, Acted, BranchId, CommitId, Error, Frame, Grant, GrantTarget, Home, KmsScope,
    Pace, Run, RunKey, Session, SnapshotRead, MAIN,
};
use worth_query_open::LocalKmsProvider;
use worth_query_ops::{EffectPosture, MemoSweepLimits};

use super::fixture::{
    grant, guarded_home, issuer, principal, text, Cad, CadOp, CadOps, EditCad, InsertPart, Part,
    PartsByName, SetPartXTransition, Unit, Vault, EDITOR, SCOPE,
};

/// A home with one part and one vault, written by an editor, and a
/// feature branch that inserted another part since. A twin world deletes
/// both on `MAIN` again, so a reader who may not see them must not tell
/// the two worlds apart, even previewing the feature's merge.
struct World {
    home: Home<Cad>,
    editor: Session<Cad>,
    part: EntityRef<Part>,
    vault: EntityRef<Vault>,
    commit: CommitId,
    head: worth_query_host::BranchHead,
    feature: BranchId,
}

fn world(deleted: bool) -> World {
    let home = guarded_home();
    let abilities = [EDITOR, &[Ability::Reveal, Ability::Merge]].concat();
    let editor = home
        .session(principal(&home, "editor", &abilities))
        .unwrap();
    let (res, _) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("bolt"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertVault {
                        scope: None,
                        label: text("v"),
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (part, vault) = (res.parts[0], res.vaults[0]);
    let commit = editor.pin().unwrap().commit();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    editor
        .act(Run::fresh(InsertPart {
            scope: None,
            name: text("nut"),
            x: 2,
            y: 2,
        }))
        .and_then(Acted::executed)
        .unwrap();
    editor.branches().switch(MAIN).unwrap();
    if deleted {
        editor
            .act(Run::fresh(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::DeletePart { part }, CadOp::DeleteVault { vault }],
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    World {
        head: editor.branch_head().unwrap(),
        home,
        editor,
        part,
        vault,
        commit,
        feature,
    }
}

/// What an operation answered: its success's shape, or its whole refusal,
/// so two worlds compare equal only when the answers are indistinguishable.
#[derive(Debug, Eq, PartialEq)]
enum Outcome {
    Done,
    Found,
    Missing,
    /// How many rows a disclosed answer held.
    Rows(u64),
    /// A live page's rows and how many rows its fold counted.
    Folded {
        rows: u64,
        count: u64,
    },
    Refused {
        code: &'static str,
        payload: String,
    },
}

impl Outcome {
    fn code(&self) -> &'static str {
        match self {
            Self::Done | Self::Found | Self::Missing | Self::Rows(_) | Self::Folded { .. } => "ok",
            Self::Refused { code, .. } => code,
        }
    }
}

fn refused(refusal: Error) -> Outcome {
    Outcome::Refused {
        code: refusal.spec().code,
        payload: format!("{refusal:?}"),
    }
}

fn outcome<T>(result: Result<T, Error>) -> Outcome {
    result.map_or_else(refused, |_| Outcome::Done)
}

/// An optional answer, kept apart by whether anything was found.
fn found<T>(result: Result<Option<T>, Error>) -> Outcome {
    match result {
        Ok(Some(_)) => Outcome::Found,
        Ok(None) => Outcome::Missing,
        Err(refusal) => refused(refusal),
    }
}

/// Performs `op` as `session`'s principal on the world's rows.
fn drive(op: FrontDoorOp, world: &World, session: &Session<Cad>) -> Outcome {
    let World {
        home,
        part,
        vault,
        commit,
        feature,
        ..
    } = world;
    let (part, vault) = (*part, *vault);
    match op {
        FrontDoorOp::OpenSession => outcome(home.session(session.principal())),
        FrontDoorOp::Read => outcome(session.pin().and_then(|pin| pin.view(part))),
        FrontDoorOp::Subscribe => outcome(session.changes()),
        FrontDoorOp::Act => outcome(
            session
                .act(Run::fresh(crate::suite::fixture::SetPartX { part, x: 9 }))
                .and_then(Acted::executed),
        ),
        FrontDoorOp::Transition => outcome(worth_query_ops::OpsHome::new(home).run_transition(
            session.principal(),
            MAIN,
            SetPartXTransition { part, x: 9 },
        )),
        FrontDoorOp::KeyedRun => outcome(
            session.act(
                Run::fresh(crate::suite::fixture::SetPartX { part, x: 9 })
                    .with_request_key(RunKey::unbounded([1; 32]).with_request([2; 32])),
            ),
        ),
        FrontDoorOp::HomeRows => {
            outcome(session.record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap()))
        }
        FrontDoorOp::Governance => outcome(
            home.govern(|tx| tx.set_principal(b"late", true))
                .map(|(answer, _)| answer),
        ),
        FrontDoorOp::DelegatedGovernance => {
            let never = worth_query_host::grant_named(b"court");
            outcome(session.revoke(GrantTarget::Branch(MAIN), never))
        }
        FrontDoorOp::Compute => outcome(session.pin().and_then(|pin| {
            pin.compute_job(
                super::fixture::budget(1_000, u64::MAX),
                worth_query_ops::CancellationSource::new().token(),
            )
        })),
        FrontDoorOp::Gesture => outcome(session.begin_gesture()),
        FrontDoorOp::Branches => outcome(session.branches().create("court")),
        FrontDoorOp::History => outcome(session.history().undo(&world.head)),
        FrontDoorOp::Blobs => outcome(session.upload_blob()),
        FrontDoorOp::Secrets => {
            let intent = reveal_intent(vault, Vault::PIN);
            let target = [GrantTarget::Entity(vault.id())];
            let proof = issuer()
                .issue(&7, session.principal(), intent, target)
                .unwrap();
            let keys = LocalKmsProvider::from_master_key([9; 32]);
            let kms = KmsScope::new("cad.vault").unwrap();
            outcome(session.reveal(vault, Vault::PIN, &proof, &keys, &kms))
        }
        FrontDoorOp::CommitInfo => found(session.commit_info(*commit)),
        FrontDoorOp::CommitLog => found(session.commit_log(None, 64).map(|page| {
            (page.records().iter())
                .find(|record| record.commit() == *commit)
                .cloned()
        })),
        FrontDoorOp::Live => {
            let live = session.live(PartsByName, Pace::immediate());
            let mut live = match live {
                Ok(live) => live.with_fold(Part::X),
                Err(refusal) => return refused(refusal),
            };
            match (live.poll(), live.folded()) {
                (Ok(Frame::Reset(page)), Some(folded)) => Outcome::Folded {
                    rows: page.rows().len() as u64,
                    count: folded.count,
                },
                (Ok(_), _) => Outcome::Missing,
                (Err(refusal), _) => refused(refusal),
            }
        }
        FrontDoorOp::PreviewMerge => {
            let review = session
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(*feature));
            match review {
                Ok(review) => {
                    use worth_query_ops::OpsReadExt;
                    let count = session
                        .pin()
                        .and_then(|before| review.with_candidate(|p| p.diff_from(&before)))
                        .map_or(u64::MAX, |rows| rows.len() as u64);
                    Outcome::Rows(count)
                }
                Err(refusal) => refused(refusal),
            }
        }
        FrontDoorOp::Effects => outcome(worth_query_ops::OpsHome::new(home).due_effects(8)),
        FrontDoorOp::Schedules => outcome(worth_query_ops::OpsHome::new(home).tick_schedules(MAIN)),
        FrontDoorOp::RetireKeyedRuns => {
            outcome(worth_query_ops::OpsHome::new(home).retire_keyed_runs(Duration::from_secs(60)))
        }
        FrontDoorOp::RetireMemos => outcome(
            worth_query_ops::OpsHome::new(home)
                .retire_memos_within_budget(MemoSweepLimits::new(8, 8)),
        ),
        FrontDoorOp::Reconcile => {
            outcome(worth_query_ops::OpsHome::new(home).reconcile_branch(MAIN))
        }
    }
}

#[test]
fn every_front_door_operation_refuses_behind_the_raised_close_fence() {
    let world = world(false);
    // The editor's session holds the home open, so the close raises the
    // fence and reports the holder.
    assert_eq!(outcome(world.home.close()).code(), "REL_HOLDERS_REMAIN");
    for &op in FrontDoorOp::ALL {
        let expected = "REL_HOME_CLOSED";
        assert_eq!(drive(op, &world, &world.editor).code(), expected, "{op:?}");
    }
}

#[test]
fn every_publishing_operation_refuses_a_principal_its_authority_does_not_admit() {
    let world = world(false);
    let stranger = world
        .home
        .govern(|tx| tx.set_principal(b"stranger", true))
        .unwrap()
        .0;
    let stranger = world.home.session(stranger).unwrap();
    for &op in FrontDoorOp::ALL {
        if matches!(
            op,
            FrontDoorOp::PreviewMerge
                | FrontDoorOp::Act
                | FrontDoorOp::KeyedRun
                | FrontDoorOp::HomeRows
                | FrontDoorOp::History
                | FrontDoorOp::DelegatedGovernance
                | FrontDoorOp::Transition
                | FrontDoorOp::Branches
                | FrontDoorOp::Gesture
                | FrontDoorOp::Secrets
        ) {
            let answer = drive(op, &world, &stranger);
            assert!(
                matches!(answer, Outcome::Refused { .. }),
                "{op:?}: {answer:?}"
            );
        }
    }
}

#[test]
fn every_view_filtered_operation_answers_a_hidden_row_as_an_absent_one() {
    let (present, absent) = (world(false), world(true));
    // A stranger holds nothing; a branch reader may read `MAIN` (its
    // commits and history) and preview merging the feature into it, but
    // is denied the scope its rows live in.
    let readers = |world: &World| {
        let stranger = world
            .home
            .govern(|tx| tx.set_principal(b"stranger", true))
            .unwrap()
            .0;
        let branch_reader = world
            .home
            .govern(|tx| tx.set_principal(b"branch reader", true))
            .unwrap()
            .0;
        let on_main = ("branch reader@main", branch_reader);
        let merges = [Ability::Read, Ability::Merge];
        grant(&world.home, on_main, &merges, GrantTarget::Branch(MAIN));
        let on_feature = ("branch reader@feature", branch_reader);
        let feature = GrantTarget::Branch(world.feature);
        grant(&world.home, on_feature, &[Ability::Read], feature);
        let rows = worth_query_host::grant_named(b"branch reader denied rows");
        let read = Rights::of(&[Ability::Read]);
        let denied = Grant::deny(rows, branch_reader, read, GrantTarget::Scope(SCOPE));
        world.home.govern(|tx| tx.grant(&denied)).unwrap();
        let branch_reader = world.home.session(branch_reader).unwrap();
        assert!(branch_reader.commit_info(world.commit).unwrap().is_some());
        [world.home.session(stranger).unwrap(), branch_reader]
    };
    let (seen_present, seen_absent) = (readers(&present), readers(&absent));
    for (in_present, in_absent) in seen_present.iter().zip(&seen_absent) {
        for &op in FrontDoorOp::ALL {
            if !matches!(
                op,
                FrontDoorOp::Governance
                    | FrontDoorOp::Effects
                    | FrontDoorOp::Schedules
                    | FrontDoorOp::RetireKeyedRuns
                    | FrontDoorOp::RetireMemos
                    | FrontDoorOp::Reconcile
            ) {
                assert_eq!(
                    drive(op, &present, in_present),
                    drive(op, &absent, in_absent),
                    "{op:?}"
                );
            }
        }
    }
}

#[test]
fn the_security_court_previews_the_feature_merge_through_the_real_diff() {
    for deleted in [false, true] {
        let world = world(deleted);
        let answer = drive(FrontDoorOp::PreviewMerge, &world, &world.editor);
        assert_eq!(
            answer,
            Outcome::Rows(1),
            "deleted: {deleted}: the nut lands"
        );
    }
}

#[test]
fn the_trusted_fleet_surface_reports_reconciliation_and_holds_effects_back() {
    let world = world(false);
    let status = worth_query_ops::OpsHome::new(&world.home)
        .reconciliation_status()
        .unwrap();
    assert!(
        status.all_reconciled && status.pending.is_empty(),
        "{status:?}"
    );
    assert!(status.reconciled.contains(&MAIN) && status.reconciled.contains(&world.feature));
    let watch = worth_query_ops::OpsHome::new(&world.home)
        .watch_reconciliation()
        .unwrap();
    let receipt = worth_query_ops::OpsHome::new(&world.home)
        .reconcile_branch(MAIN)
        .unwrap();
    assert_eq!(
        receipt.commit(),
        None,
        "a reconciled branch publishes nothing"
    );
    assert_eq!(watch.poll().unwrap(), (Vec::new(), 0));
    let effects = &world.home;
    assert_eq!(
        worth_query_ops::OpsHome::new(effects)
            .effect_posture()
            .unwrap(),
        EffectPosture::Live
    );
    worth_query_ops::OpsHome::new(effects)
        .set_effect_posture(EffectPosture::Inert)
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(effects)
            .effect_posture()
            .unwrap(),
        EffectPosture::Inert
    );
}
