//! Preparation across target movement, inherited history and dependent edits.
use super::super::{
    bookmark_races::race_clock,
    fixture::{config_at, Hole},
};
use super::*;
use worth_query_host::BranchProtection;

fn race_target(fast_forward: bool) {
    let disk = RamDisk::new();
    let clock = race_clock();
    let (home, s, a, b, merged) =
        deployed_on(open_on(RamMedia::new(&disk), config_at(clock.clone())));
    let actor = s.principal();
    let racing = home.session(actor).unwrap();
    let other = s.branches().create("other").unwrap();
    racing.branches().switch(other).unwrap();
    write(&racing, b, 77).unwrap();
    racing.branches().switch(MAIN).unwrap();
    if !fast_forward {
        for y in [5, 0] {
            s.act::<Edit, _>(Run::Fresh, a.id(), None, |w| w.set(a, Part::Y, y))
                .unwrap();
        }
    }
    let choices = Resolutions::new();
    assert_eq!(
        racing
            .branches()
            .preview_merge(other, &choices)
            .unwrap()
            .fast_forward(),
        fast_forward
    );
    // The final wall read stamps the staged log entry, before its append.
    let start = clock.reads();
    s.branches()
        .prepare_undo_merge(merged, "calibration")
        .unwrap();
    let reads = clock.reads() - start;
    clock.arm(reads - 1, move || {
        racing
            .branches()
            .merge_branch(other, &choices, None, None)
            .unwrap();
    });
    let result = s.branches().prepare_undo_merge(merged, "rollback");
    assert!(clock.ran());
    drop((s, home));
    let home = open_on(RamMedia::new(&disk), config());
    let s = home.session(actor).unwrap();
    assert_eq!(s.pin().unwrap().view(b).unwrap().x, 77);
    match result {
        Ok(proposal) => assert!(s
            .branches()
            .preview_merge(proposal, &Resolutions::new())
            .is_err()),
        Err(_) => assert!(s.branches().lookup("rollback").is_err()),
    }
}

#[test]
fn a_target_merge_between_staging_and_append_reopens() {
    race_target(false);
}

#[test]
fn a_target_fast_forward_between_staging_and_append_reopens() {
    race_target(true);
}

#[test]
fn a_later_child_refuses_the_revert_and_releases_the_name() {
    let (_home, s, _, b, _) = deployed(&RamDisk::new());
    let (new, merged) = merged_insert(&s, b);
    let br = s.branches();
    s.act::<Edit, _>(Run::Fresh, new.id(), None, |w| {
        w.insert_owned(new, Hole { slot: 1, depth: 3 })
    })
    .unwrap();
    assert!(br.prepare_undo_merge(merged, "rollback").is_err());
    assert!(br.lookup("rollback").is_err());
    br.create("rollback").unwrap();
}

#[test]
fn a_caller_without_the_delete_right_releases_only_the_fork_its_refused_undo_made() {
    let (home, s, _, b, _) = deployed(&RamDisk::new());
    let (new, merged) = merged_insert(&s, b);
    let rights: Vec<_> = (OWNER.iter().copied())
        .filter(|right| *right != Ability::Delete)
        .collect();
    let limited = home.session(principal(&home, "limited", &rights)).unwrap();
    let br = limited.branches();
    br.prepare_undo_merge(merged, "prepared").unwrap();
    assert!(br.delete("prepared").is_err());
    s.act::<Edit, _>(Run::Fresh, new.id(), None, |w| {
        w.insert_owned(new, Hole { slot: 1, depth: 3 })
    })
    .unwrap();
    assert!(br.prepare_undo_merge(merged, "refused").is_err());
    assert!(s.branches().lookup("refused").is_err());
    assert!(br.prepare_undo_merge(merged, "prepared").is_err());
    s.branches().lookup("prepared").unwrap();
}

#[test]
fn a_crash_while_releasing_the_name_keeps_the_refusal_and_a_discardable_fork() {
    let disk = RamDisk::new();
    let (home, s, _, b, _) = deployed(&disk);
    let (new, merged) = merged_insert(&s, b);
    s.act::<Edit, _>(Run::Fresh, new.id(), None, |w| {
        w.insert_owned(new, Hole { slot: 1, depth: 3 })
    })
    .unwrap();
    let actor = s.principal();
    drop((s, home));
    let opening = open_on(RamMedia::new(&disk), config())
        .media_counters()
        .file_syncs();
    // The fork syncs first. The refused revert writes nothing, so the
    // second sync is the deletion's.
    let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 2, FaultEffect::CrashBefore);
    {
        let home = open_on(RamMedia::with_faults(&disk, plan), config());
        let s = home.session(actor).unwrap();
        let refusal = s.branches().prepare_undo_merge(merged, "rollback");
        assert!(
            format!("{refusal:?}").contains("MergeConflicts"),
            "{refusal:?}"
        );
        assert!(write(&s, b, 8).is_err(), "the disk is gone");
    }
    let home = open_on(RamMedia::new(&disk), config());
    let s = home.session(actor).unwrap();
    let br = s.branches();
    let left = br.lookup("rollback").unwrap();
    assert!(br.preview_merge(left, &Resolutions::new()).is_err());
    br.delete("rollback").unwrap();
    br.create("rollback").unwrap();
}

#[test]
fn a_fork_can_rehearse_an_inherited_first_parent_merge() {
    let (home, s, a, _, merged) = deployed(&RamDisk::new());
    let env = home.fork_environment(&s, "staging/rehearse").unwrap();
    let b = s.branches();
    b.switch(env).unwrap();
    let proposal = b.prepare_undo_merge(merged, "rollback").unwrap();
    let choices = Resolutions::new();
    let digest = b.preview_merge(proposal, &choices).unwrap().digest();
    b.undo_merge(merged, proposal, &choices, digest).unwrap();
    assert_eq!(s.pin().unwrap().view(a).unwrap().x, 10);
    b.switch(MAIN).unwrap();
    assert_eq!(s.pin().unwrap().view(a).unwrap().x, 11);
}

#[test]
fn protected_promotion_records_the_merge_and_the_other_approval_even_if_the_lander_approved_first()
{
    let (home, _, a, _, _) = deployed(&RamDisk::new());
    let rights = [OWNER, &[Ability::Protect, Ability::Approve]].concat();
    let mut actors = [
        principal(&home, "one", &rights),
        principal(&home, "two", &rights),
    ];
    actors.sort();
    let ops = home.session(actors[0]).unwrap();
    let qa = home.session(actors[1]).unwrap();
    let b = ops.branches();
    b.protect(
        MAIN,
        BranchProtection::open()
            .forbid_direct_writes()
            .require_distinct_approver(),
    )
    .unwrap();
    let env = home.fork_environment(&ops, "staging/next").unwrap();
    b.switch(env).unwrap();
    write(&ops, a, 12).unwrap();
    b.switch(MAIN).unwrap();
    let choices = Resolutions::new();
    let review = b.preview_merge(env, &choices).unwrap();
    assert!(!review.fast_forward());
    let digest = review.digest();
    let approval = qa
        .branches()
        .approve_plan((MAIN, env), &choices, digest)
        .unwrap();
    let merged = b
        .merge_branch(env, &choices, Some(digest), Some(&approval))
        .unwrap()
        .commit()
        .unwrap();
    let log = ops.commit_log(None, 1).unwrap();
    let record = &log.records()[0];
    assert_eq!(record.parents().len(), 2);
    assert!(!record.approvers().is_empty());
    let undo = b.prepare_undo_merge(merged, "rollback").unwrap();
    let digest = b.preview_merge(undo, &choices).unwrap().digest();
    b.approve_plan((MAIN, undo), &choices, digest).unwrap();
    qa.branches()
        .approve_plan((MAIN, undo), &choices, digest)
        .unwrap();
    b.undo_merge(merged, undo, &choices, digest).unwrap();
    assert_eq!(ops.pin().unwrap().view(a).unwrap().x, 11);
}

fn merged_insert(s: &Session<Cad>, b: EntityRef<Part>) -> (EntityRef<Part>, CommitId) {
    let br = s.branches();
    let f = br.create("new").unwrap();
    br.switch(f).unwrap();
    let (new, _) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| {
            w.insert(part("new", 1, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    br.switch(MAIN).unwrap();
    write(s, b, 7).unwrap();
    let merged = br
        .merge_branch(f, &Resolutions::new(), None, None)
        .unwrap()
        .commit()
        .unwrap();
    (new, merged)
}

#[test]
fn hidden_edges_never_disclose_a_conflict_count() {
    use super::super::fixture::{grant, Attached};
    use worth_query_host::GrantTarget;
    let world = |count| {
        let (home, s, _, b, _) = deployed(&RamDisk::new());
        let (new, merged) = merged_insert(&s, b);
        let who = home.governance().register_principal(b"limited").unwrap();
        grant(&home, ("branch", who), OWNER, GrantTarget::Branch(MAIN));
        grant(
            &home,
            ("service", who),
            OWNER,
            GrantTarget::Entity(new.id()),
        );
        let limited = home.session(who).unwrap();
        assert!(limited.pin().unwrap().view(new).is_ok());
        for i in 0..count {
            let (hidden, _) = s
                .act::<Edit, _>(Run::Fresh, new.id(), None, |w| {
                    let hidden = w.insert(part(&format!("hidden-{i}"), 1, 0))?;
                    w.relate::<Attached>(hidden, new)?;
                    Ok(hidden)
                })
                .and_then(Acted::executed)
                .unwrap();
            assert!(limited.pin().unwrap().view(hidden).is_err());
        }
        let refusal = limited
            .branches()
            .prepare_undo_merge(merged, "undo")
            .unwrap_err();
        let message = format!("{refusal:?}");
        assert!(!message.contains("MergeConflicts"), "{message}");
        assert!(s.branches().lookup("undo").is_err());
        message
    };
    assert_eq!(world(1), world(2));
}
