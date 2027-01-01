//! One assembly inspection shared by the merge reviewer and the landed pin.
mod graph;

use super::{
    apply, editor, ins, open, open_with_report, Assembly, EditOp, Inspection, Occurrence, Test,
    Weight,
};
use crate::suite::one_job::{AskOnce, SaveOnce};
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, Ability, BoundedString, EntityRef, Rights,
};
use worth_query_host::{
    Error, Grant, GrantTarget, Home, NameSelection, ResolvedName, ReviewTarget, Session, MAIN,
};
use worth_query_open::RamDisk;
use worth_query_ops::{OpsConflictReviewExt, OpsHome, OpsReadExt};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "assembly.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "assembly.ordinal", role = Role)]
pub struct Ordinal {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "assembly.names", entity = Occurrence, role = Role, split(Side = Ordinal))]
pub struct Names;

type Part = EntityRef<Occurrence>;

fn reviewer(home: &Home<Assembly>) -> Test<Session<Assembly>> {
    let s = editor(home)?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"review"),
            s.principal(),
            Rights::of(&[Ability::Fork, Ability::Merge]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    Ok(s)
}

#[test]
fn candidate_resolves_new_renamed_and_deleted_holders_without_moving_main() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let init = apply(
        &s,
        vec![
            EditOp::InsertAndName {
                weight: 1,
                transform: 3,
                label: BoundedString::new("original")?,
            },
            EditOp::InsertAndName {
                weight: 2,
                transform: 3,
                label: BoundedString::new("removed")?,
            },
        ],
    )?;
    let [root, removed]: [_; 2] = init.parts.try_into().map_err(|_| "expected 2 parts")?;
    let [old, retired]: [_; 2] = init.names.try_into().map_err(|_| "expected 2 names")?;
    let b = s.branches();
    let source = b.create("split")?;
    b.switch(source)?;
    let inserted = apply(&s, vec![ins(3), ins(4)])?;
    let [child, other]: [_; 2] = inserted.parts.try_into().map_err(|_| "expected 2 parts")?;
    let split = apply(
        &s,
        vec![
            EditOp::Split {
                parent: old.id().to_bytes(),
                first_idx: 1,
                first: child,
                second_idx: 2,
                second: other,
            },
            EditOp::Name {
                part: root,
                label: BoundedString::new("replacement")?,
            },
            EditOp::Delete { part: removed },
        ],
    )?;
    let [first, _, new]: [_; 3] = split.names.try_into().map_err(|_| "expected 3 names")?;
    b.switch(MAIN)?;
    let review = b.review(ReviewTarget::Merge(source))?;
    review.with_candidate(|p| {
        assert_eq!(p.name_of(root.id())?, Some(new));
        assert_eq!(
            p.resolve_name(new, NameSelection::Exact)?,
            ResolvedName::Exact(root.id())
        );
        assert_eq!(p.name_of(child.id())?, Some(first));
        assert_eq!(p.verify_name(first.id().to_bytes())?, first);
        assert_eq!(p.lineage_of(child)?.map(|l| l.parents), Some(vec![old]));
        assert_eq!(
            p.resolve_side::<Names, _>(old, Role::Side, &Ordinal { index: 1 })?,
            ResolvedName::Exact(child.id())
        );
        assert_eq!(p.name_of(removed.id())?, None);
        assert!(matches!(
            p.resolve_name(retired, NameSelection::Exact)?,
            ResolvedName::Retired { .. }
        ));
        Ok(())
    })?;
    let main = s.pin()?;
    assert_eq!(main.name_of(root.id())?, Some(old));
    assert_eq!(main.name_of(removed.id())?, Some(retired));
    assert!(!main.exists(child)?);
    assert!(main.verify_name(new.id().to_bytes()).is_err());
    Ok(())
}

fn withdraw(home: &Home<Assembly>, s: &Session<Assembly>, row: Part) -> Result<(), Error> {
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"withdraw"),
            s.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(row.id()),
        ))
    })?;
    Ok(())
}

#[test]
fn a_hidden_candidate_name_and_producer_subject_answer_like_an_absent_one() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let b = s.branches();
    let clear = b.create("clear")?;
    let private = b.create("private")?;
    b.switch(private)?;
    let created = apply(
        &s,
        vec![EditOp::InsertAndName {
            weight: 8,
            transform: 3,
            label: BoundedString::new("private")?,
        }],
    )?;
    let row = *created.parts.first().ok_or("missing part")?;
    let name = *created.names.first().ok_or("missing name")?;
    b.switch(MAIN)?;
    let visible = b.review(ReviewTarget::Merge(private))?;
    assert_eq!(visible.with_candidate(|p| p.name_of(row.id()))?, Some(name));
    withdraw(&home, &s, row)?;
    let observe = |source| {
        let review = b.review(ReviewTarget::Merge(source))?;
        review.with_candidate(|p| {
            assert_eq!(p.name_of(row.id())?, None);
            assert!(p.lineage_of(row)?.is_none());
            let refusal = |e: Error| (e.kind(), e.to_string());
            let verify = p.verify_name(name.id().to_bytes()).map_err(refusal);
            let resolve = p.resolve_name(name, NameSelection::Exact).map_err(refusal);
            assert!(verify.is_err() && resolve.is_err());
            let output = p.once::<Weight>(Inspection::Placement(row));
            assert!(matches!(output, Err(ref e) if e.not_found().is_some()));
            Ok((verify, resolve, output.map_err(refusal)))
        })
    };
    assert_eq!(observe(private)?, observe(clear)?);
    Ok(())
}

#[test]
fn nested_candidate_reads_match_landing_and_leave_no_writes_even_at_crash() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = reviewer(&home)?;
    let who = s.principal();
    let parts = apply(&s, vec![ins(0), ins(4)])?.parts;
    let [owner, part]: [_; 2] = parts.try_into().map_err(|_| "expected 2 parts")?;
    apply(&s, vec![EditOp::Relate { child: part, owner }])?;
    let b = s.branches();
    let source = b.create("assembly")?;
    b.switch(source)?;
    apply(
        &s,
        vec![
            EditOp::SetWeight { part, weight: 8 },
            EditOp::SetTransform { part, transform: 7 },
            EditOp::InsertAndRelate {
                weight: 7,
                transform: 3,
                owner,
            },
        ],
    )?;
    b.switch(MAIN)?;
    apply(
        &s,
        vec![EditOp::SetTransform {
            part: owner,
            transform: 5,
        }],
    )?;
    let reading = Inspection::Assembly(owner);
    assert_eq!(
        OpsHome::new(&home)
            .memo_writer()
            .save::<Weight>(&s.pin()?, reading)?,
        20
    );
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    let before = b.list("")?;
    let head = s.pin()?.commit();
    let memo = worth_query_ops::OpsHome::new(&home).memo_stats()?;
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    let review = b.review(ReviewTarget::Merge(source))?;
    assert!(!review.fast_forward());
    let candidate = review.with_candidate(|p| {
        let value = p.once::<Weight>(reading)?;
        assert_eq!(value, 10 + 8 + 14 + 7 + 6);
        assert_eq!(worth_query_ops::OpsHome::new(&home).memo_stats()?, memo);
        assert_eq!(b.list("")?, before);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home).media_counters().writes,
            writes
        );
        disk.crash();
        Ok(value)
    })?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    drop((s, home));
    let (home, report) = open_with_report(&disk)?;
    assert!(report.from_checkpoint);
    assert_eq!(report.replayed, 0);
    let s = home.session(who)?;
    assert_eq!(s.pin()?.commit(), head);
    assert_eq!(s.branches().list("")?, before);
    assert_eq!(home.save::<Weight>(&s.pin()?, reading)?, 20);
    assert_eq!(worth_query_ops::OpsHome::new(&home).memo_stats()?.misses, 0);
    s.branches().merge_branch(source, None, None)?;
    assert_eq!(home.save::<Weight>(&s.pin()?, reading)?, candidate);
    Ok(())
}

#[test]
fn a_candidate_reuses_a_nested_assembly_until_the_merge_reaches_a_member() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let parts = apply(&s, vec![ins(0), ins(4), ins(9)])?.parts;
    let [owner, part, apart]: [_; 3] = parts.try_into().map_err(|_| "expected 3 parts")?;
    apply(&s, vec![EditOp::Relate { child: part, owner }])?;
    let b = s.branches();
    let source = b.create("assembly")?;
    let reading = Inspection::Assembly(owner);
    let sample = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<Weight>(&s.pin()?, Some(&reading))
    };
    let before = sample()?;
    let saved = home.save::<Weight>(&s.pin()?, reading)?;
    assert_eq!(sample()?.since(before)?.settlement.executions, 1);
    let preview = |change: (Part, u64)| -> Test<(u64, u64)> {
        b.switch(source)?;
        apply(
            &s,
            vec![EditOp::SetWeight {
                part: change.0,
                weight: change.1,
            }],
        )?;
        b.switch(MAIN)?;
        let review = b.review(ReviewTarget::Merge(source))?;
        let before = sample()?;
        let seen = review.with_candidate(|p| p.once::<Weight>(reading))?;
        Ok((seen, sample()?.since(before)?.settlement.preview_executions))
    };
    assert_eq!(preview((apart, 90))?, (saved, 0));
    let (seen, ran) = preview((part, 5))?;
    assert!(seen > saved);
    assert_eq!(ran, 1);
    Ok(())
}

#[test]
fn withdrawal_before_release_withholds_candidate_name_and_nested_output() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let b = s.branches();
    let source = b.create("named")?;
    b.switch(source)?;
    let created = apply(
        &s,
        vec![EditOp::InsertAndName {
            weight: 1,
            transform: 3,
            label: BoundedString::new("part")?,
        }],
    )?;
    let row = *created.parts.first().ok_or("missing part")?;
    let name = *created.names.first().ok_or("missing name")?;
    b.switch(MAIN)?;
    let review = b.review(ReviewTarget::Merge(source))?;
    let answer = review.with_candidate(|p| {
        let found = p.name_of(row.id())?;
        let value = p.once::<Weight>(Inspection::Assembly(row))?;
        assert_eq!((found, value), (Some(name), 6));
        withdraw(&home, &s, row)?;
        Ok((found, value))
    });
    assert!(matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    Ok(())
}
