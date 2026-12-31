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

use super::fixture::{config, editor_home, part, principal, Cad, Edit, Part, EDITOR, OWNER};

mod expected_deletion;

fn part_named(name: &str) -> Part {
    part(name, 1, 1)
}

pub(super) fn insert(session: &Session<Cad>, label: &str) -> Result<(), Error> {
    let acted = session.act(Run::fresh(session.principal(), Edit {}), |w, _| {
        w.insert(part_named(label))
    });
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
        insert(&editor, "early").unwrap_err().refusal_kind(),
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
    assert_eq!(deleted.unwrap_err().refusal_kind(), RefusalKind::Protection);
}

#[test]
fn a_fork_is_deleted_by_a_delete_holder_who_holds_no_merge_right() {
    let home = super::fixture::ram_home();
    let contributor = [EDITOR, &[Ability::Delete]].concat();
    let ada = home.session(principal(&home, "ada", &contributor)).unwrap();
    let bo = home.session(principal(&home, "bo", EDITOR)).unwrap();
    ada.branches().create("ada/sandbox").unwrap();
    let refused = bo.branches().delete("ada/sandbox");
    assert_eq!(refused.unwrap_err().refusal_kind(), RefusalKind::Authz);
    ada.branches().delete("ada/sandbox").unwrap();
    assert_eq!(
        ada.branches()
            .lookup("ada/sandbox")
            .unwrap_err()
            .refusal_kind(),
        RefusalKind::NotFound
    );
    // A fork's ceiling decides whether `Delete` reaches it.
    let kept = Rights::of(&[Ability::Enter, Ability::Read, Ability::Commit]);
    let durable = DurabilityPolicy::PowerLossDurable;
    ada.branches()
        .fork("ada/pinned", durable, ForkGrantCeiling::at_most(kept))
        .unwrap();
    let pinned = ada.branches().delete("ada/pinned");
    assert_eq!(pinned.unwrap_err().refusal_kind(), RefusalKind::Authz);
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

/// An application's own refusal, or the front door's.
#[derive(Debug)]
enum Filing {
    Duplicate,
    Refused(Error),
}

impl From<Error> for Filing {
    fn from(error: Error) -> Self {
        Self::Refused(error)
    }
}

#[test]
fn a_write_refusing_with_the_applications_error_lands_nothing() {
    let (home, editor) = editor_home();
    let before = editor.pin().unwrap().commit();
    let who = editor.principal();
    let duplicate = editor.try_act::<_, _, Filing>(Run::fresh(who, Edit {}), |w, _| {
        w.insert(part_named("duplicate"))?;
        Err::<(), _>(Filing::Duplicate)
    });
    assert!(matches!(duplicate, Err(Filing::Duplicate)), "{duplicate:?}");
    assert_eq!(editor.pin().unwrap().commit(), before);

    let keyed = Some(RunKey::unbounded([1; 32]).with_request([2; 32]));
    let once = editor.try_act::<_, _, Filing>(
        {
            let request = Run::fresh(who, Edit {});
            match keyed {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |w, _| {
            w.insert(part_named("keyed"))?;
            Err::<(), _>(Filing::Duplicate)
        },
    );
    assert!(matches!(once, Err(Filing::Duplicate)), "{once:?}");
    assert_eq!(editor.pin().unwrap().commit(), before);
    let retried = editor.try_act::<_, _, Filing>(
        {
            let request = Run::fresh(who, Edit {});
            match keyed {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |w, _| w.insert(part_named("keyed")).map_err(Filing::from),
    );
    assert!(matches!(retried, Ok(Acted::Executed(..))), "{retried:?}");

    let viewer = home
        .session(principal(&home, "viewer", &[Ability::Read]))
        .unwrap();
    let viewing = viewer.principal();
    let refused = viewer.try_act::<_, _, Filing>(Run::fresh(viewing, Edit {}), |w, _| {
        w.insert(part_named("by a viewer")).map_err(Filing::from)
    });
    let Err(Filing::Refused(error)) = refused.and_then(|acted| Ok(acted.executed()?)) else {
        panic!("a viewer's write is the front door's refusal");
    };
    assert_eq!(error.refusal_kind(), RefusalKind::Authz);
}
