//! Public cutover, through both landing paths and both recovery paths.
use super::fixture::{
    config, grant, open_on, principal, text, Cad, InsertPart, Part, SetPartX, SetPartY, OWNER,
};
use worth_query_decl::lowering::RefOrigin;
use worth_query_decl::{Ability, BranchProtection, EntityRef};
use worth_query_host::{
    Acted, BranchId, CommitId, Error, GrantTarget, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::TagChange;
use worth_query_ops::{OpsCommittedExt, OpsSessionBranchesExt};
use RefOrigin::{BranchHead, LandedCommit};

fn freeze() -> BranchProtection {
    BranchProtection::open().forbid_direct_writes()
}

fn change(s: &Session<Cad>, row: EntityRef<Part>, value: i64) -> Result<u64, Error> {
    s.act(Run::fresh(SetPartY {
        part: row,
        y: value,
    }))
    .and_then(Acted::executed)
    .map(|(_, receipt)| receipt.lsn())
}

fn seed(s: &Session<Cad>) -> EntityRef<Part> {
    s.act(Run::fresh(InsertPart {
        scope: None,
        name: text("gear"),
        x: 0,
        y: 0,
    }))
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn verify(
    s: &Session<Cad>,
    source: BranchId,
    row: EntityRef<Part>,
    before: CommitId,
    landed: CommitId,
    from: CommitId,
) {
    let b = s.branches();
    assert_eq!(s.pin().unwrap().commit(), landed);
    assert_eq!(s.pin().unwrap().view(row).unwrap().y, 1);
    assert_eq!(b.tag(MAIN, 7).unwrap(), Some(landed));
    assert_eq!(b.protection(source).unwrap(), freeze());
    b.switch(source).unwrap();
    assert_eq!(s.pin().unwrap().commit(), from);
    assert!(change(s, row, 2).is_err());
    for (name, at) in [
        ("snapshot/before", before),
        ("snapshot/after", landed),
        ("release/current", landed),
    ] {
        let pin = b.lookup(name).unwrap();
        b.switch(pin).unwrap();
        assert_eq!(s.pin().unwrap().commit(), at);
        let error = change(s, row, 3).unwrap_err();
        if name == "release/current" {
            assert_eq!(b.protection(pin).unwrap(), freeze().forbid_delete());
        } else {
            assert!(
                matches!(worth_query_runtime::error_inner(&error), worth_query_runtime::ErrorInner::Relational(e) if **e==worth_relational::Error::BranchPinned(pin)),
                "{error:?}"
            );
        }
    }
    b.switch(MAIN).unwrap();
}

#[test]
fn a_single_frame_pins_the_opening_and_landed_heads_through_replay_and_checkpoint() {
    for diverge in [false, true] {
        let disk = RamDisk::new();
        let home = open_on(RamMedia::new(&disk), config());
        let who = principal(&home, "publisher", OWNER);
        grant(
            &home,
            ("protect", who),
            &[Ability::Protect],
            GrantTarget::Branch(MAIN),
        );
        let s = home.session(who).unwrap();
        let row = seed(&s);
        let source = s.branches().create("stage").unwrap();
        if diverge {
            s.act(Run::fresh(SetPartX { part: row, x: 7 }))
                .and_then(Acted::executed)
                .unwrap();
        }
        let before = s.pin().unwrap().commit();
        s.branches()
            .change_tag(MAIN, 7, TagChange::Create(before))
            .unwrap();
        s.branches().switch(source).unwrap();
        let last = change(&s, row, 1).unwrap();
        let from = s.pin().unwrap().commit();
        s.branches().switch(MAIN).unwrap();
        let refs = s
            .branches()
            .ref_transaction()
            .unwrap()
            .pin("snapshot/before", BranchHead)
            .pin("snapshot/after", LandedCommit)
            .pin("release/current", LandedCommit)
            .tag(7, Some(before), LandedCommit)
            .protect(source, freeze());
        let plan = refs.review(source).unwrap();
        let receipt = refs
            .merge(source, Some(plan.digest().unwrap()), None)
            .unwrap();
        assert_eq!(receipt.lsn(), last + 1);
        let landed = receipt.commit().unwrap();
        assert_ne!(landed, before);
        assert_eq!(landed != from, diverge);
        verify(&s, source, row, before, landed, from);
        drop((s, home));
        for checkpoint in [false, true] {
            let reopened = open_on(RamMedia::new(&disk), config());
            let reader = reopened.session(who).unwrap();
            verify(&reader, source, row, before, landed, from);
            if !checkpoint {
                worth_query_ops::OpsHome::new(&reopened)
                    .checkpoint()
                    .unwrap();
            }
        }
    }
}

#[test]
fn late_protection_denial_stale_tag_and_conflicts_leave_every_ref_untouched() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "lander", OWNER);
    let s = home.session(who).unwrap();
    let row = seed(&s);
    let b = s.branches();
    let source = b.create("stage").unwrap();
    let initial = s.pin().unwrap().commit();
    b.change_tag(MAIN, 7, TagChange::Create(initial)).unwrap();
    b.switch(source).unwrap();
    change(&s, row, 1).unwrap();
    b.switch(MAIN).unwrap();
    s.act(Run::fresh(SetPartX { part: row, x: 3 }))
        .and_then(Acted::executed)
        .unwrap();
    let attempt = |expected| {
        b.ref_transaction()
            .unwrap()
            .pin("release", LandedCommit)
            .tag(7, expected, LandedCommit)
            .protect(source, freeze())
            .merge(source, None, None)
    };
    let unchanged = |before| {
        assert_eq!(s.pin().unwrap().commit(), before);
        assert!(b.lookup("release").is_err());
        assert_eq!(b.tag(MAIN, 7).unwrap(), Some(initial));
        assert_eq!(b.protection(source).unwrap(), BranchProtection::open());
    };
    let before = s.pin().unwrap().commit();
    let denied = attempt(Some(initial)).err().unwrap();
    assert!(
        matches!(worth_query_runtime::error_inner(&denied),worth_query_runtime::ErrorInner::Authz(e) if matches!(**e,worth_authz::Error::MissingRight{ability:Ability::Protect,..})),
        "{denied:?}"
    );
    unchanged(before);
    grant(
        &home,
        ("protect", who),
        &[Ability::Protect],
        GrantTarget::Branch(source),
    );
    assert_eq!(attempt(None).err().unwrap().spec().code, "REL_TAG_MOVED");
    unchanged(before);
    change(&s, row, 2).unwrap();
    let head = s.pin().unwrap().commit();
    assert!(matches!(attempt(Some(initial)),Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS"));
    unchanged(head);
}

#[test]
fn stationary_publications_and_up_to_date_merges_use_the_current_head() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "publisher", OWNER);
    grant(
        &home,
        ("protect", who),
        &[Ability::Protect],
        GrantTarget::Branch(MAIN),
    );
    let s = home.session(who).unwrap();
    let row = seed(&s);
    let b = s.branches();
    let source = b.create("same").unwrap();
    let head = s.pin().unwrap().commit();
    let feed = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    let start = b
        .ref_transaction()
        .unwrap()
        .pin("export", BranchHead)
        .tag(8, None, BranchHead)
        .publish(None)
        .unwrap();
    let events = feed.poll().unwrap().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].lsn, events[0].actor), (start.lsn(), Some(who)));
    assert_eq!(b.tag(MAIN, 8).unwrap(), Some(head));
    assert!(b
        .ref_transaction()
        .unwrap()
        .tag(9, None, BranchHead)
        .pin("export", BranchHead)
        .publish(None)
        .is_err());
    assert_eq!(b.tag(MAIN, 9).unwrap(), None);
    let done = b
        .ref_transaction()
        .unwrap()
        .pin("current", LandedCommit)
        .tag(9, None, LandedCommit)
        .protect(MAIN, freeze())
        .merge(source, None, None)
        .unwrap();
    assert_eq!(done.lsn(), start.lsn() + 1);
    assert_eq!(b.tag(MAIN, 9).unwrap(), Some(head));
    assert_eq!(b.protection(MAIN).unwrap(), freeze());
    assert!(change(&s, row, 2).is_err());
    for name in ["export", "current"] {
        b.switch(b.lookup(name).unwrap()).unwrap();
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}
