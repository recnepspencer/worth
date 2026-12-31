//! A branch's lifecycle answers to rights named for it: one protection
//! rule is lifted without rebuilding the rest, a fork is deleted by a
//! holder of `Delete` with no merge right, and the open report says
//! whether the home was created. A write may refuse with the application's
//! own error, landing nothing.

use crate::suite::fixture::cad;
use worth_query_decl::{Ability, BranchProtection, Rights};
use worth_query_host::{
    Acted, DurabilityPolicy, Error, ForkGrantCeiling, GrantTarget, RefusalKind, Run, RunKey,
    Session, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{BranchOperation, ProtectionRule};

use super::fixture::{
    config, editor_home, principal, text, Cad, FilePart, Filing, InsertPart, EDITOR, OWNER,
};

mod expected_deletion;

pub(super) fn insert(session: &Session<Cad>, label: &str) -> Result<(), Error> {
    let acted = session.act(Run::fresh(InsertPart {
        scope: None,
        name: text(label),
        x: 1,
        y: 1,
    }));
    acted.and_then(Acted::executed).map(drop)
}

#[test]
fn lifting_one_protection_rule_keeps_every_other_rule() {
    let guarded = BranchProtection::open()
        .forbid_direct_writes()
        .forbid_delete()
        .require_distinct_approver();
    let lifted = guarded.without(ProtectionRule::Forbid(BranchOperation::DirectWrite));
    let kept = BranchProtection::open()
        .forbid_delete()
        .require_distinct_approver();
    assert_eq!(lifted, kept);
    assert_eq!(
        lifted.without(ProtectionRule::DistinctApprover),
        BranchProtection::open().forbid_delete()
    );

    let (home, editor) = editor_home();
    let release = editor.branches().create("release/1.0").unwrap();
    let deletes = ("editor deletes", editor.principal());
    super::fixture::grant(
        &home,
        deletes,
        &[Ability::Delete],
        GrantTarget::Branch(release),
    );
    editor.branches().switch(release).unwrap();
    assert_eq!(
        insert(&editor, "early").unwrap_err().kind(),
        RefusalKind::Protection
    );
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let protection = governance.protection(release).unwrap();
    let direct = ProtectionRule::Forbid(BranchOperation::DirectWrite);
    governance
        .protect(release, protection.without(direct))
        .unwrap();
    insert(&editor, "direct").unwrap();
    editor.branches().switch(MAIN).unwrap();
    let deleted = editor.branches().delete("release/1.0");
    assert_eq!(deleted.unwrap_err().kind(), RefusalKind::Protection);
}

#[test]
fn a_fork_is_deleted_by_a_delete_holder_who_holds_no_merge_right() {
    let home = super::fixture::ram_home();
    let contributor = [EDITOR, &[Ability::Delete]].concat();
    let ada = home.session(principal(&home, "ada", &contributor)).unwrap();
    let bo = home.session(principal(&home, "bo", EDITOR)).unwrap();
    ada.branches().create("ada/sandbox").unwrap();
    let refused = bo.branches().delete("ada/sandbox");
    assert_eq!(refused.unwrap_err().kind(), RefusalKind::Authz);
    ada.branches().delete("ada/sandbox").unwrap();
    assert_eq!(
        ada.branches().lookup("ada/sandbox").unwrap_err().kind(),
        RefusalKind::NotFound
    );
    // A fork's ceiling decides whether `Delete` reaches it.
    let kept = Rights::of(&[Ability::Enter, Ability::Read, Ability::Commit]);
    let durable = DurabilityPolicy::PowerLossDurable;
    ada.branches()
        .fork("ada/pinned", durable, ForkGrantCeiling::at_most(kept))
        .unwrap();
    let pinned = ada.branches().delete("ada/pinned");
    assert_eq!(pinned.unwrap_err().kind(), RefusalKind::Authz);
}

#[test]
fn an_open_reports_a_created_home_only_when_its_media_held_nothing() {
    let disk = RamDisk::new();
    let (home, opened) = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&disk),
        config(),
    ))
    .open()
    .unwrap();
    assert!(opened.created);
    let owner = principal(&home, "owner", OWNER);
    insert(&home.session(owner).unwrap(), "journaled").unwrap();
    // Dropped without a close: the media holds a journal and no checkpoint.
    drop(home);
    let (_home, reopened) = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&disk),
        config(),
    ))
    .open()
    .unwrap();
    assert!(!reopened.created);
}

#[test]
fn a_write_refusing_with_the_applications_error_lands_nothing() {
    let (home, editor) = editor_home();
    let before = editor.pin().unwrap().commit();
    let duplicate = editor.act(Run::fresh(FilePart {
        name: text("duplicate"),
        reject_duplicate: true,
    }));
    assert!(matches!(duplicate, Err(Filing::Duplicate)), "{duplicate:?}");
    assert_eq!(editor.pin().unwrap().commit(), before);

    let keyed = RunKey::unbounded([1; 32]).with_request([2; 32]);
    let once = editor.act(
        Run::fresh(FilePart {
            name: text("keyed"),
            reject_duplicate: true,
        })
        .with_request_key(keyed),
    );
    assert!(matches!(once, Err(Filing::Duplicate)), "{once:?}");
    assert_eq!(editor.pin().unwrap().commit(), before);
    let retried = editor.act(
        Run::fresh(FilePart {
            name: text("keyed"),
            reject_duplicate: false,
        })
        .with_request_key(keyed),
    );
    assert!(matches!(retried, Ok(Acted::Executed(..))), "{retried:?}");

    let viewer = home
        .session(principal(&home, "viewer", &[Ability::Read]))
        .unwrap();
    let refused = viewer.act(Run::fresh(FilePart {
        name: text("by a viewer"),
        reject_duplicate: false,
    }));
    let Err(Filing::Refused(error)) = refused.and_then(|acted| Ok(acted.executed()?)) else {
        panic!("a viewer's write is the front door's refusal");
    };
    assert_eq!(error.kind(), RefusalKind::Authz);
}
