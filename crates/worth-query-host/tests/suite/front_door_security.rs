//! The front door's operation table, certified exhaustively: every
//! operation in `FrontDoorOp::ALL` refuses behind a raised close fence as
//! its row says, refuses a principal its row's authority does not admit,
//! and answers a principal who may not see a row exactly as if the row were
//! absent. The driver matches every operation, so a new one does not
//! compile until it is driven here.

use worth_query_decl::EntityRef;
use worth_query_host::{
    reveal_intent, Ability, CommitId, Disclosure, Error, ExecutionBudget, Fence, FrontDoorOp,
    GrantTarget, Home, KmsScope, LocalKmsProvider, PrincipalPolicy, ReadAccess, Session, MAIN,
};

use super::fixture::{guarded_home, issuer, part, principal, text, Cad, Part, Unit, Vault, EDITOR};

/// A home with one part and one vault, written by an editor. A twin world
/// deletes both again, so a reader who may not see them must not tell the
/// two worlds apart.
struct World {
    home: Home<Cad>,
    editor: Session<Cad>,
    part: EntityRef<Part>,
    vault: EntityRef<Vault>,
    commit: CommitId,
}

fn world(deleted: bool) -> World {
    let home = guarded_home();
    let abilities = [EDITOR, &[Ability::Reveal]].concat();
    let editor = home
        .session(principal(&home, "editor", &abilities))
        .unwrap();
    let ((part, vault), _) = (editor.batch().unwrap())
        .run(|w| {
            let vault = Vault {
                label: text("v"),
                pin: None,
                drawing: None,
            };
            Ok((w.insert(part("bolt", 1, 1))?, w.insert(vault)?))
        })
        .unwrap();
    let commit = editor.pin().unwrap().commit();
    if deleted {
        (editor.batch().unwrap())
            .run(|w| {
                w.delete(part)?;
                w.delete(vault)
            })
            .unwrap();
    }
    World {
        home,
        editor,
        part,
        vault,
        commit,
    }
}

fn outcome<T>(result: Result<T, Error>) -> &'static str {
    result.map_or_else(|refusal| refusal.spec().code, |_| "ok")
}

/// Performs `op` as `session`'s principal on the world's rows.
fn drive(op: FrontDoorOp, world: &World, session: &Session<Cad>) -> &'static str {
    let World {
        home,
        part,
        vault,
        commit,
        ..
    } = world;
    let (part, vault) = (*part, *vault);
    match op {
        FrontDoorOp::OpenSession => outcome(home.session(session.principal())),
        FrontDoorOp::Read => outcome(session.get(part)),
        FrontDoorOp::Subscribe => outcome(session.subscribe_changes()),
        FrontDoorOp::Batch => outcome(
            session
                .batch()
                .and_then(|b| b.run(|w| w.set(part, Part::X, 9))),
        ),
        FrontDoorOp::Transition => outcome(home.with_program_transition(
            session.principal(),
            MAIN,
            |w| w.set(part, Part::X, 9),
        )),
        FrontDoorOp::KeyedRun => {
            outcome(session.run_with_key([1; 32], [2; 32], |w| w.set(part, Part::X, 9)))
        }
        FrontDoorOp::HomeRows => outcome(session.put_record(Unit {
            code: text("mm"),
            per_metre: 1_000,
            supplier: None,
        })),
        FrontDoorOp::Governance => outcome(home.governance().register_principal(b"late")),
        FrontDoorOp::Compute => {
            outcome(session.compute_job("court", ExecutionBudget::new(Some(1_000), None)))
        }
        FrontDoorOp::Gesture => outcome(session.begin_gesture()),
        FrontDoorOp::Branches => outcome(session.branches().create("court")),
        FrontDoorOp::History => outcome(session.history().undo()),
        FrontDoorOp::Blobs => outcome(session.blobs().writer()),
        FrontDoorOp::Secrets => {
            let intent = reveal_intent(vault, Vault::PIN);
            let target = [GrantTarget::Entity(vault.id())];
            let proof = issuer()
                .issue(&7, session.principal(), intent, target)
                .unwrap();
            let keys = LocalKmsProvider::from_master_key([9; 32]);
            let kms = KmsScope::new("cad.vault").unwrap();
            outcome(
                session
                    .secrets()
                    .reveal(vault, Vault::PIN, &proof, &keys, &kms),
            )
        }
        FrontDoorOp::CommitInfo => outcome(session.commit_info(*commit)),
    }
}

#[test]
fn every_front_door_operation_refuses_behind_the_raised_close_fence() {
    let world = world(false);
    // The editor's session holds the home open, so the close raises the
    // fence and reports the holder.
    assert_eq!(outcome(world.home.close()), "REL_HOLDERS_REMAIN");
    for &op in FrontDoorOp::ALL {
        let expected = match op.admitted_while_closing() {
            true => "ok",
            false => "REL_HOME_CLOSED",
        };
        assert_eq!(drive(op, &world, &world.editor), expected, "{op:?}");
    }
}

#[test]
fn every_publishing_operation_refuses_a_principal_its_authority_does_not_admit() {
    let world = world(false);
    let stranger = world
        .home
        .governance()
        .register_principal(b"stranger")
        .unwrap();
    let stranger = world.home.session(stranger).unwrap();
    for &op in FrontDoorOp::ALL {
        let spec = op.spec();
        let publishes = matches!(spec.fence, Fence::Publication | Fence::EntryThenPublication);
        let decided_for_principal = spec.principal != PrincipalPolicy::Trusted;
        if publishes && decided_for_principal {
            assert_ne!(drive(op, &world, &stranger), "ok", "{op:?}");
        }
    }
}

#[test]
fn every_view_filtered_operation_answers_a_hidden_row_as_an_absent_one() {
    let (present, absent) = (world(false), world(true));
    let stranger = |world: &World| {
        let who = world
            .home
            .governance()
            .register_principal(b"stranger")
            .unwrap();
        world.home.session(who).unwrap()
    };
    let (seen_present, seen_absent) = (stranger(&present), stranger(&absent));
    for &op in FrontDoorOp::ALL {
        if op.spec().disclosure == Disclosure::ViewFiltered {
            assert_eq!(
                drive(op, &present, &seen_present),
                drive(op, &absent, &seen_absent),
                "{op:?}"
            );
        }
    }
}
