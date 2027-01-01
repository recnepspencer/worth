//! A preview admits exactly whom the commit admits, and shows its actor
//! exactly what the committed head would: a row outside the actor's
//! scopes stays hidden, and a field it may not read stays withheld. A
//! single-use step-up it demands stays unspent until a commit spends it.

use worth_query_decl::{Ability, BranchProtection};
use worth_query_host::{
    action_intent, Acted, Error, GrantTarget, Run, Session, SnapshotRead, MAIN,
};

use super::super::fixture::{
    entrant, grant, guarded_home, issuer, principal, Invoice, EDITED_ELSEWHERE, EDITOR, OWNER,
    SCOPE, VIEWER,
};
use super::{draw, preview, ram, refused_preview, upload, DrawOp, Sheets, KIND};

/// Asserts previewing `ops` meets the very error committing it does.
fn refused_alike(session: &Session<Sheets>, ops: Vec<DrawOp>) {
    let previewed = refused_preview(session, ops.clone());
    let committed = draw(session, ops).unwrap_err();
    assert_eq!(format!("{previewed:?}"), format!("{committed:?}"));
}

#[test]
fn a_preview_refuses_every_actor_and_scope_the_commit_refuses() {
    let home = ram();
    let drafter = home.session(principal(&home, "drafter", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    // Writes the shared scope's rows but may only enter the branch.
    let scribe = entrant(&home, "scribe");
    grant(
        &home,
        ("scribe@rows", scribe),
        EDITOR,
        GrantTarget::Scope(SCOPE),
    );
    let scribe = home.session(scribe).unwrap();
    let base = draw(
        &drafter,
        vec![DrawOp::Insert {
            kind: KIND,
            size: 10,
        }],
    )
    .unwrap()
    .0
    .sheets[0];
    let insert = vec![DrawOp::Insert {
        kind: KIND,
        size: 20_000,
    }];
    let resize = vec![DrawOp::SetSize {
        row: base,
        size: 20_000,
    }];
    for session in [&viewer, &stranger, &scribe] {
        refused_alike(session, insert.clone());
        refused_alike(session, resize.clone());
    }
    let elsewhere = EDITED_ELSEWHERE[0];
    refused_alike(
        &drafter,
        vec![DrawOp::InsertInScope {
            scope: elsewhere.get(),
            kind: KIND,
            size: 1,
        }],
    );
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let declared = governance.protection(MAIN).unwrap();
    let guarded = BranchProtection::open().forbid_direct_writes();
    governance.protect(MAIN, guarded).unwrap();
    refused_alike(&drafter, insert.clone());
    governance.protect(MAIN, declared).unwrap();
    let retired = principal(&home, "retired", EDITOR);
    let session = home.session(retired).unwrap();
    governance.deactivate_principal(retired).unwrap();
    refused_alike(&session, insert);
    refused_alike(&session, resize);
}

#[test]
fn a_preview_hides_and_withholds_exactly_what_the_committed_head_does() {
    let home = ram();
    let elsewhere = EDITED_ELSEWHERE[0];
    let owner = principal(&home, "owner", OWNER);
    grant(
        &home,
        ("owner@elsewhere", owner),
        OWNER,
        GrantTarget::Scope(elsewhere),
    );
    let owner = home.session(owner).unwrap();
    let hidden = draw(
        &owner,
        vec![DrawOp::InsertInScope {
            scope: elsewhere.get(),
            kind: KIND,
            size: 20_000,
        }],
    )
    .unwrap()
    .0
    .sheets[0];
    let clerk = &[Ability::Read, Ability::Write];
    let clerk = home.session(principal(&home, "clerk", clerk)).unwrap();
    refused_alike(
        &clerk,
        vec![DrawOp::SetSize {
            row: hidden,
            size: 11,
        }],
    );
    let staged = upload(&clerk, &[9; 20_000]);
    let filed = vec![DrawOp::InsertWithBlob {
        size: 30_000,
        staged,
    }];
    let (previewed, unseen) = preview(&clerk, filed.clone(), |out, snapshot| {
        let filed = out.sheets[0];
        assert!(!snapshot.exists(hidden)?);
        Ok((super::seen(snapshot, filed), super::seen(snapshot, hidden)))
    })
    .unwrap();
    let missing = Err::<(), _>(Error::not_found_entity(hidden.id()));
    assert_eq!(unseen, format!("{missing:?} {missing:?} {missing:?}"));
    assert!(previewed.contains("Withheld"), "{previewed}");
    let filed = draw(&clerk, filed).unwrap().0.sheets[0];
    let pin = clerk.pin().unwrap();
    assert_eq!(previewed, super::seen(&pin, filed));
    assert_eq!(unseen, super::seen(&pin, hidden));
    let owned = preview(&owner, vec![DrawOp::Noop], |_, snapshot| {
        Ok(super::seen(snapshot, hidden))
    });
    assert_eq!(owned.unwrap(), super::seen(&owner.pin().unwrap(), hidden));
}

#[test]
fn a_preview_demands_a_single_use_step_up_without_spending_it() {
    let home = guarded_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (bolt, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let intent = action_intent(
        editor.principal(),
        Invoice {
            part: bolt,
            set_x: Some(2),
            set_cost: None,
        },
    )
    .unwrap();
    let target = [GrantTarget::Entity(bolt.id())];
    let once = issuer()
        .issue(&7, editor.principal(), intent, target)
        .unwrap();
    let previewed = |proof| {
        let run = worth_query_host::Run::fresh(Invoice {
            part: bolt,
            set_x: Some(2),
            set_cost: None,
        });
        let run = if let Some(proof) = proof {
            run.with_proof(proof)
        } else {
            run
        };
        editor.preview(run, |(), snapshot| Ok(snapshot.view(bolt)?.x))
    };
    let missing = previewed(None);
    assert!(
        matches!(missing, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "{missing:?}"
    );
    assert_eq!(previewed(Some(&once)).unwrap(), 2);
    assert_eq!(previewed(Some(&once)).unwrap(), 2);
    assert_eq!(editor.pin().unwrap().view(bolt).unwrap().x, 1);
    editor
        .act(
            Run::fresh(Invoice {
                part: bolt,
                set_x: Some(2),
                set_cost: None,
            })
            .with_proof(&once),
        )
        .and_then(Acted::executed)
        .unwrap();
    let spent = previewed(Some(&once));
    assert!(
        matches!(spent, Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired),
        "{spent:?}"
    );
}
