//! One assembly inspection shared by the merge reviewer and the landed pin.
mod graph;

use super::{
    edit, editor, item, open, open_with_report, Assembly, Mass, Member, Occurrence, Placed, Test,
    Weight,
};
use worth_query_decl::{
    EntityRef, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthRelation,
};
use worth_query_host::{
    Ability, Confined, Error, Grant, GrantTarget, Home, NameSelection, RamDisk, Reading,
    ResolvedName, Rights, Session, SnapshotRead, MAIN,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "assembly.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "assembly.ordinal", role = Role)]
pub struct Ordinal {
    index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "assembly.names", entity = Occurrence, role = Role, split(Side = Ordinal))]
pub struct Names;

type Part = EntityRef<Occurrence>;

fn reviewer(home: &Home<Assembly>) -> Test<Session<Assembly>> {
    let s = editor(home)?;
    let g = home.governance();
    g.grant(&Grant::allow(
        g.grant_id(b"review"),
        s.principal(),
        Rights::of(&[Ability::Fork, Ability::Merge]),
        GrantTarget::Branch(MAIN),
    ))?;
    Ok(s)
}

#[test]
fn candidate_resolves_new_renamed_and_deleted_holders_without_moving_main() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let (root, old, removed, retired) = edit(&s, |w| {
        let root = w.insert(item(1))?;
        let removed = w.insert(item(2))?;
        let old = w.name_entity(root, "assembly.names", b"original")?.0;
        let retired = w.name_entity(removed, "assembly.names", b"removed")?.0;
        Ok((root, old, removed, retired))
    })?;
    let b = s.branches();
    let source = b.create("split")?;
    b.switch(source)?;
    let (child, names, new) = edit(&s, |w| {
        let child = w.insert(item(3))?;
        let other = w.insert(item(4))?;
        let parts = [(Ordinal { index: 1 }, child), (Ordinal { index: 2 }, other)];
        let names = w.split_entity::<Names, _>(old, Role::Side, &parts)?;
        let new = w.name_entity(root, "assembly.names", b"replacement")?.0;
        w.delete(removed)?;
        Ok((child, names, new))
    })?;
    b.switch(MAIN)?;
    let review = b.preview_merge(source, None)?;
    let first = *names.first().ok_or("missing child name")?;
    review.with_candidate(&review.resolutions(), |p| {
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
    let g = home.governance();
    g.grant(&Grant::deny(
        g.grant_id(b"withdraw"),
        s.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(row.id()),
    ))?;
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
    let (row, name) = edit(&s, |w| {
        let row = w.insert(item(8))?;
        Ok((row, w.name_entity(row, "assembly.names", b"private")?.0))
    })?;
    b.switch(MAIN)?;
    let visible = b.preview_merge(private, None)?;
    assert_eq!(
        visible.with_candidate(&visible.resolutions(), |p| p.name_of(row.id()))?,
        Some(name)
    );
    withdraw(&home, &s, row)?;
    let observe = |source| {
        let review = b.preview_merge(source, None)?;
        review.with_candidate(&review.resolutions(), |p| {
            assert_eq!(p.name_of(row.id())?, None);
            assert!(p.lineage_of(row)?.is_none());
            let refusal = |e: Error| (e.kind(), e.to_string());
            let verify = p.verify_name(name.id().to_bytes()).map_err(refusal);
            let resolve = p.resolve_name(name, NameSelection::Exact).map_err(refusal);
            assert!(verify.is_err() && resolve.is_err());
            let output = p.produce::<Weight>(Reading::for_rows(b"placement", &[row.id()]), |c| {
                c.produced::<Placed, _>(row)?
                    .ok_or(Error::NotFound(row.id()))
            });
            assert!(matches!(output, Err(Error::NotFound(_))));
            Ok((verify, resolve, output.map_err(refusal)))
        })
    };
    assert_eq!(observe(private)?, observe(clear)?);
    Ok(())
}

fn inspect(c: &Confined<'_, Assembly>, owner: Part) -> Result<u64, Error> {
    let position = c
        .produced::<Placed, _>(owner)?
        .ok_or(Error::NotFound(owner.id()))?;
    let range = [owner.id()];
    let members = Reading::for_relation_owners(Member::RELATION, &range);
    let weight = c.produce::<Weight, _, _>(members, |child| {
        let batch = child.neighbors_in_many::<Member, Mass>(&[owner], 10)?;
        let mut total = 0;
        for &id in batch.for_source(owner) {
            total += batch.target(id).ok_or(Error::NotFound(id.id()))?.weight;
            total += child.produce::<Weight, _, _>(
                Reading::for_rows(b"placement", &[id.id()]),
                |part| {
                    part.produced::<Placed, _>(id)?
                        .ok_or(Error::NotFound(id.id()))
                },
            )?;
        }
        Ok(total)
    })?;
    Ok(position + weight)
}

#[test]
fn nested_candidate_reads_match_landing_and_leave_no_writes_even_at_crash() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = reviewer(&home)?;
    let who = s.principal();
    let (owner, part) = edit(&s, |w| {
        let owner = w.insert(item(0))?;
        let part = w.insert(item(4))?;
        w.relate::<Member>(part, owner)?;
        Ok((owner, part))
    })?;
    let b = s.branches();
    let source = b.create("assembly")?;
    b.switch(source)?;
    edit(&s, |w| {
        w.set(part, Occurrence::WEIGHT, 8)?;
        w.set(part, Occurrence::TRANSFORM, 7)?;
        let extra = w.insert(item(7))?;
        w.relate::<Member>(extra, owner)
    })?;
    b.switch(MAIN)?;
    edit(&s, |w| w.set(owner, Occurrence::TRANSFORM, 5))?;
    let rows = [owner.id()];
    let reading = Reading::for_rows(b"assembly", &rows);
    let evaluate = |c: &Confined<'_, Assembly>| inspect(c, owner);
    assert_eq!(
        home.memo_writer()
            .produce_persisted::<Weight>(&s.pin()?, reading, evaluate)?,
        20
    );
    home.checkpoint()?;
    let before = b.list("")?;
    let head = s.pin()?.commit();
    let memo = home.memo_stats()?;
    let writes = home.media_counters().writes;
    let review = b.preview_merge(source, None)?;
    assert!(!review.fast_forward());
    let candidate = review.with_candidate(&review.resolutions(), |p| {
        let value = p.produce::<Weight>(reading, evaluate)?;
        assert_eq!(value, 10 + 8 + 14 + 7 + 6);
        assert_eq!(home.memo_stats()?, memo);
        assert_eq!(b.list("")?, before);
        assert_eq!(home.media_counters().writes, writes);
        disk.crash();
        Ok(value)
    })?;
    assert_eq!(home.media_counters().writes, writes);
    drop((s, home));
    let (home, report) = open_with_report(&disk)?;
    assert!(report.from_checkpoint);
    assert_eq!(report.replayed, 0);
    let s = home.session(who)?;
    assert_eq!(s.pin()?.commit(), head);
    assert_eq!(s.branches().list("")?, before);
    assert_eq!(
        home.produce_persisted::<Weight>(&s.pin()?, reading, evaluate)?,
        20
    );
    assert_eq!(home.memo_stats()?.misses, 0);
    s.branches().merge_branch(source, None, None, None)?;
    assert_eq!(
        home.produce_persisted::<Weight>(&s.pin()?, reading, evaluate)?,
        candidate
    );
    Ok(())
}

#[test]
fn a_candidate_reuses_a_nested_assembly_until_the_merge_reaches_a_member() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let (owner, part, apart) = edit(&s, |w| {
        let owner = w.insert(item(0))?;
        let part = w.insert(item(4))?;
        let apart = w.insert(item(9))?;
        w.relate::<Member>(part, owner)?;
        Ok((owner, part, apart))
    })?;
    let b = s.branches();
    let source = b.create("assembly")?;
    let rows = [owner.id()];
    let reading = Reading::for_rows(b"assembly", &rows);
    let runs = std::cell::Cell::new(0);
    let evaluate = |c: &Confined<'_, Assembly>| {
        runs.set(runs.get() + 1);
        inspect(c, owner)
    };
    let saved = home.produce_persisted::<Weight>(&s.pin()?, reading, evaluate)?;
    assert_eq!(runs.take(), 1);
    let preview = |change: (Part, u64)| -> Test<(u64, u32)> {
        b.switch(source)?;
        edit(&s, |w| w.set(change.0, Occurrence::WEIGHT, change.1))?;
        b.switch(MAIN)?;
        let review = b.preview_merge(source, None)?;
        let seen = review.with_candidate(&review.resolutions(), |p| {
            p.produce::<Weight>(reading, evaluate)
        })?;
        Ok((seen, runs.take()))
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
    let (row, name) = edit(&s, |w| {
        let row = w.insert(item(1))?;
        Ok((row, w.name_entity(row, "assembly.names", b"part")?.0))
    })?;
    b.switch(MAIN)?;
    let review = b.preview_merge(source, None)?;
    let answer = review.with_candidate(&review.resolutions(), |p| {
        let found = p.name_of(row.id())?;
        let value = p.produce::<Weight>(Reading::for_rows(b"assembly", &[row.id()]), |c| {
            inspect(c, row)
        })?;
        assert_eq!((found, value), (Some(name), 6));
        withdraw(&home, &s, row)?;
        Ok((found, value))
    });
    assert!(matches!(answer, Err(Error::ReleaseUnavailable)));
    Ok(())
}
