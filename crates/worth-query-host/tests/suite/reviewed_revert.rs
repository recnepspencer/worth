//! Inspection and publication through the application facade.
use super::fixture::{config, open_on, part, principal, Cad, Edit, Part, OWNER};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, CommitId, RamDisk, RamMedia, RevertSide, Run, Session, SnapshotRead, TransactionKind,
};

fn write(s: &Session<Cad>, row: EntityRef<Part>, x: Option<i64>, y: Option<i64>) -> CommitId {
    s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
        if let Some(x) = x {
            d.set(row, Part::X, x)?;
        }
        if let Some(y) = y {
            d.set(row, Part::Y, y)?;
        }
        Ok(())
    })
    .and_then(Acted::executed)
    .unwrap()
    .1
    .commit()
    .unwrap()
}

fn start(disk: &RamDisk) -> (worth_query_host::Home<Cad>, Session<Cad>, EntityRef<Part>) {
    let home = open_on(RamMedia::new(disk), config());
    let s = home.session(principal(&home, "maker", OWNER)).unwrap();
    let (row, _) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(part("plate", 2, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    (home, s, row)
}

fn vectors() -> Vec<i64> {
    include_str!("../../../../proofs/lean/merge_candidate/MergeCandidate.lean")
        .lines()
        .find_map(|s| s.strip_prefix("def revertVectors : List Nat := ["))
        .unwrap()
        .trim_end_matches(']')
        .split(", ")
        .map(|x| x.parse().unwrap())
        .collect()
}
#[test]
fn later_sibling_survives_reopen() {
    let disk = RamDisk::new();
    let (home, s, row) = start(&disk);
    let who = s.principal();
    let selected = write(&s, row, Some(3), None);
    write(&s, row, None, Some(9));
    let current = write(&s, row, Some(4), None);
    let b = s.branches();
    assert!(b.revert_commit(selected).is_err());
    let r = b.review_revert(selected).unwrap();
    assert_eq!(r.current(), current);
    assert_eq!(r.selected(), selected);
    let feed = home.diagnostics().subscribe_transactions().unwrap();
    let sides = r
        .inspect_sides(|a, b, c| Ok([a.view(row)?.x, b.view(row)?.x, c.view(row)?.x]))
        .unwrap();
    assert_eq!(sides, vectors()[..3]);
    assert!(r.inspect(|_| Ok(())).is_err());
    let [field] = r.field_conflicts() else {
        panic!("one disputed thickness")
    };
    let candidate = |side| {
        r.choose(field, side)
            .unwrap()
            .inspect(|v| {
                let p = v.view(row)?;
                Ok((p.x, p.y))
            })
            .unwrap()
    };
    let (keep, values) = candidate(RevertSide::KeepCurrent);
    assert_eq!(values, (vectors()[5], vectors()[3]));
    drop(keep);
    let (restore, values) = candidate(RevertSide::RestoreBefore);
    assert_eq!(values, (vectors()[4], vectors()[3]));
    assert!(feed.poll().unwrap().unwrap().is_empty());
    assert_eq!(s.pin().unwrap().commit(), current);
    let landed = b.land_revert(restore).unwrap().commit().unwrap();
    assert_eq!(feed.poll().unwrap().unwrap().len(), 1);
    drop(feed);
    drop(s);
    drop(home);
    let reopened = open_on(RamMedia::new(&disk), config());
    let s = reopened.session(who).unwrap();
    let info = s.commit_info(landed).unwrap().unwrap();
    assert_eq!(info.kind(), TransactionKind::Revert);
    assert_eq!(info.parents(), &[current]);
    assert_eq!(info.replayed_from(), Some(selected));
    let p = s.pin().unwrap().view(row).unwrap();
    assert_eq!((p.x, p.y), (2, 9));
}

use super::fixture::{SCOPE, VIEWER};
use worth_query_decl::BranchProtection;
use worth_query_host::{Error, GrantTarget, MAIN};
use RevertSide::{KeepCurrent, RestoreBefore};

#[test]
fn choice_scope_requires_fresh_subject_actor_and_target() {
    let (home, s, row) = start(&RamDisk::new());
    let other = home.session(principal(&home, "other", OWNER)).unwrap();
    let b = s.branches();
    let selected = write(&s, row, Some(3), Some(8));
    let head = write(&s, row, Some(4), Some(9));
    let review = || b.review_revert(selected).unwrap();
    let r = review();
    let twin = review();
    assert_eq!(r.field_conflicts().len(), 2);
    assert!(r.choose(&twin.field_conflicts()[0], KeepCurrent).is_err());
    assert!(r.choose_edge(&r.conflicts()[0], KeepCurrent).is_err());
    let resolve = |first: usize| {
        let one = r
            .choose(&r.field_conflicts()[first], RestoreBefore)
            .unwrap();
        assert!(one
            .choose(&r.field_conflicts()[1 - first], RestoreBefore)
            .is_err());
        let both = one
            .choose(&one.field_conflicts()[0], RestoreBefore)
            .unwrap();
        both.inspect(|v| {
            let p = v.view(row)?;
            Ok((p.x, p.y))
        })
        .unwrap()
    };
    let (a, x) = resolve(0);
    let (c, y) = resolve(1);
    assert_eq!((a.digest(), x), (c.digest(), y));
    assert_eq!(x, (2, 0));
    assert!(other.branches().land_revert(a).is_err());
    let work = b.create("work").unwrap();
    b.switch(work).unwrap();
    assert!(b.land_revert(c).is_err());
    assert_eq!(s.pin().unwrap().commit(), head);
    b.switch(MAIN).unwrap();
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn protection_admits_shared_and_delete_only_but_never_direct_closed() {
    let (home, s, row) = start(&RamDisk::new());
    let b = s.branches();
    let shared = BranchProtection::open().share_workspace();
    for policy in [shared, shared.forbid_delete()] {
        home.governance().protect(MAIN, policy).unwrap();
        let selected = write(&s, row, Some(3), None);
        let r = b.review_revert(selected).unwrap();
        assert!(b
            .land_revert(r.inspect(|_| Ok(())).unwrap().0)
            .unwrap()
            .changed());
        assert_eq!(s.pin().unwrap().view(row).unwrap().x, 2);
    }
    let selected = write(&s, row, Some(3), None);
    home.governance()
        .protect(MAIN, shared.forbid_direct_writes())
        .unwrap();
    let before = s.branch_head().unwrap();
    let (shown, x) = b
        .review_revert(selected)
        .unwrap()
        .inspect(|v| Ok(v.view(row)?.x))
        .unwrap();
    assert_eq!(x, 2);
    let start = home.media_counters();
    for error in [
        b.land_revert(shown).unwrap_err(),
        b.revert_commit(selected).unwrap_err(),
    ] {
        assert!(
            matches!(&error,Error::Authz(e) if matches!(**e,worth_authz::Error::DirectWriteForbidden{..})),
            "{error:?}"
        );
    }
    assert_eq!(
        home.media_counters().since(&start).writes as i64,
        vectors()[8]
    );
    assert_eq!(s.branch_head().unwrap(), before);
}

#[test]
fn stale_and_revoked_answers_never_escape() {
    let (home, s, row) = start(&RamDisk::new());
    let selected = write(&s, row, Some(3), None);
    let b = s.branches();
    let stage = || {
        b.review_revert(selected)
            .unwrap()
            .inspect(|_| Ok(()))
            .unwrap()
            .0
    };
    let shown = stage();
    s.undo(&s.branch_head().unwrap()).unwrap();
    s.redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(s.pin().unwrap().commit(), selected);
    assert!(b.land_revert(shown).is_err());
    let shown = stage();
    home.governance()
        .protect(MAIN, BranchProtection::open().forbid_delete())
        .unwrap();
    assert!(b.land_revert(shown).is_err());
    let r = b.review_revert(selected).unwrap();
    let answer = r.inspect_sides(|_, v, _| {
        let x = v.view(row)?.x;
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"maker"),
            )
        })?;
        Ok(x)
    });
    assert!(
        matches!(answer, Err(Error::ReleaseUnavailable)),
        "{answer:?}"
    );
}

#[test]
fn disclosure_withholds_clean_and_disputed_selections_alike() {
    let twin = |later| {
        let (home, s, row) = start(&RamDisk::new());
        let limited = home.session(principal(&home, "limited", VIEWER)).unwrap();
        let selected = write(&s, row, Some(3), None);
        write(&s, row, later, Some(9));
        let b = s.branches();
        let branch = b.create("foreign").unwrap();
        b.switch(branch).unwrap();
        let foreign = write(&s, row, Some(6), None);
        b.switch(MAIN).unwrap();
        assert_eq!(
            b.review_revert(selected).unwrap().conflicts().len(),
            usize::from(later.is_some())
        );
        assert!(limited.commit_info(selected).unwrap().is_some());
        let unknown = |session: &Session<Cad>, id| {
            let e = session.branches().review_revert(id).err().unwrap();
            assert!(
                matches!(&e,Error::Relational(r) if matches!(**r,worth_relational::Error::UnknownCommit(_))),
                "{e:?}"
            );
            format!("{:?}", e.spec())
        };
        let safe = unknown(&limited, selected);
        assert_eq!(safe, unknown(&s, foreign));
        safe
    };
    assert_eq!(twin(None), twin(Some(4)));
}

#[test]
fn keep_current_publishes_no_empty_record() {
    let (_home, s, row) = start(&RamDisk::new());
    let selected = write(&s, row, Some(3), None);
    write(&s, row, Some(4), None);
    let before = s.branch_head().unwrap();
    let b = s.branches();
    let r = b.review_revert(selected).unwrap();
    let kept = r.choose(&r.field_conflicts()[0], KeepCurrent).unwrap();
    let receipt = b.land_revert(kept.inspect(|_| Ok(())).unwrap().0).unwrap();
    assert!(!receipt.changed());
    assert_eq!(receipt.lsn(), 0);
    assert_eq!(s.branch_head().unwrap(), before);
}

mod sequence;

#[test]
fn stale_and_revoked_expiring_write_and_wrong_purpose() {
    use super::fixture::{clock, config_at, grant};
    use std::time::Duration;
    use worth_query_decl::{PurposeId, Rights, Timestamp};
    use worth_query_host::Grant;
    let time = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let row = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(part("part", 2, 0))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let id = write(&s, row, Some(3), None);
    let who = home
        .govern(|tx| tx.set_principal(b"temporary", true))
        .unwrap()
        .0;
    grant(&home, ("temporary", who), OWNER, GrantTarget::Branch(MAIN));
    let target = GrantTarget::Scope(SCOPE);
    let access = Grant::allow(
        worth_query_host::grant_named(b"window"),
        who,
        Rights::of(OWNER),
        target,
    )
    .expiring_at(Timestamp::from_unix_micros(1_000_001));
    home.govern(|tx| tx.grant(&access)).unwrap();
    let temp = home.session(who).unwrap();
    let b = temp.branches();
    let r = b.review_revert(id).unwrap();
    let inspect = || r.inspect(|_| Ok(())).unwrap().0;
    let changed = home
        .session(who)
        .unwrap()
        .with_purpose(Some(PurposeId::new(17)));
    assert!(changed.branches().land_revert(inspect()).is_err());
    let shown = inspect();
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(b.land_revert(shown).is_err());
    assert_eq!(s.pin().unwrap().commit(), id);
}

#[test]
fn refused_callback_and_unwind_install_nothing() {
    let (home, s, row) = start(&RamDisk::new());
    let id = write(&s, row, Some(3), None);
    let r = s.branches().review_revert(id).unwrap();
    let media = home.media_counters();
    let error = r.inspect(|_| Err::<(), _>(Error::ReleaseUnavailable));
    assert!(matches!(error, Err(Error::ReleaseUnavailable)));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = r.inspect::<()>(|_| panic!("cancel review"));
    }))
    .is_err());
    assert_eq!(home.media_counters().since(&media).writes, 0);
    assert_eq!(s.pin().unwrap().commit(), id);
}

#[test]
fn choice_scope_drops_prior_placement_tokens() {
    use super::fixture::{grant, EDITED_ELSEWHERE};
    let (home, s, row) = start(&RamDisk::new());
    let [a, b] = EDITED_ELSEWHERE;
    let place = |scope, n| {
        s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
            d.move_scope(row, scope)?;
            d.set(row, Part::X, n)
        })
        .and_then(Acted::executed)
        .unwrap()
        .1
        .commit()
        .unwrap()
    };
    for (name, scope) in [("a", a), ("b", b)] {
        grant(
            &home,
            (name, s.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
    }
    let selected = place(a, 3);
    place(b, 4);
    let branches = s.branches();
    let r = branches.review_revert(selected).unwrap();
    let old = r.edge_conflicts().next().unwrap();
    let resolved = r.choose_edge(old, RestoreBefore).unwrap();
    assert!(resolved.choose_edge(old, KeepCurrent).is_err());
    let resolved = if let [field] = resolved.field_conflicts() {
        resolved.choose(field, KeepCurrent).unwrap()
    } else {
        resolved
    };
    let (shown, x) = resolved.inspect(|v| Ok(v.view(row)?.x)).unwrap();
    assert!(branches.land_revert(shown).unwrap().changed());
    assert_eq!(s.pin().unwrap().view(row).unwrap().x, x);
}

#[test]
fn reverting_creation_keeps_or_removes_the_later_aspect_with_its_row() {
    use super::fixture::{text, Drafted};
    let (_home, s, row) = start(&RamDisk::new());
    let birth = s.pin().unwrap().commit();
    s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
        d.attach(row, Drafted { by: text("ada") })
    })
    .and_then(Acted::executed)
    .unwrap();
    let b = s.branches();
    let review = b.review_revert(birth).unwrap();
    let [conflict] = review.lifecycle_conflicts() else {
        panic!("one lifecycle dispute")
    };
    let land = |side| {
        let resolved = review.choose_lifecycle(conflict, side).unwrap();
        let (shown, exists) = resolved.inspect(|v| v.exists(row)).unwrap();
        assert_eq!(exists, side == KeepCurrent);
        b.land_revert(shown).unwrap()
    };
    assert!(!land(KeepCurrent).changed());
    let pin = s.pin().unwrap();
    assert_eq!(pin.view(row).unwrap().name, text::<64>("plate"));
    let drafted = pin.aspect::<Drafted>(row).unwrap().unwrap();
    assert_eq!(drafted.decode().unwrap().by, text::<16>("ada"));
    assert!(land(RestoreBefore).changed());
    assert!(!s.pin().unwrap().exists(row).unwrap());
}
