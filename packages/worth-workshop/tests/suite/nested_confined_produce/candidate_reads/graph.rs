//! Membership, placement and changes as the assembly reviewer sees them.
use super::super::{edit, item, open, Assembly, Edit, Mass, Member, Occurrence, Test, Weight};
use super::{reviewer, withdraw, Part};
use crate::suite::one_job::AskOnce;
use worth_query_decl::{Ability, Rights, ScopeKey};
use worth_query_host::{
    ChangeKind, EdgeChangeKind, Error, Grant, GrantTarget, Home, ReviewTarget, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::RamDisk;
use worth_query_ops::{NeighborBatch, OpsReadExt};

fn inspector(home: &Home<Assembly>, reads: GrantTarget) -> Test<Session<Assembly>> {
    let who = home.govern(|tx| tx.set_principal(b"inspector", true))?.0;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"inspect"),
            who,
            Rights::of(&[Ability::Enter, Ability::Commit, Ability::Merge]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"members"),
            who,
            Rights::of(&[Ability::Read]),
            reads,
        ))
    })?;
    Ok(home.session(who)?)
}

// Removing membership changes only the relation that granted this read.
// Revoking a grant outright would invalidate even an empty observation.
fn detach(editor: &Session<Assembly>, part: Part, owner: Part) -> Result<(), Error> {
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.unrelate::<Member>(part, owner)
        })?
        .executed()?;
    Ok(())
}

#[test]
fn losing_inherited_access_withholds_a_producer_only_action_preview() -> Test {
    let home = open(&RamDisk::new())?;
    let editor = reviewer(&home)?;
    let (owner, part) = edit(&editor, |w| {
        let pair = (w.insert(item(0))?, w.insert(item(9))?);
        w.relate::<Member>(pair.1, pair.0)?;
        Ok(pair)
    })?;
    let s = inspector(&home, GrantTarget::Entity(owner.id()))?;
    let answer = s.preview(
        Run::fresh(s.principal(), Edit {}),
        |_, _| Ok(()),
        |(), p| {
            let value = p.once::<Weight>(super::Inspection::Mass(part))?;
            assert_eq!(value, 9);
            detach(&editor, part, owner)?;
            Ok(value)
        },
    );
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{answer:?}"
    );
    assert!(!s.pin()?.exists(part)?);
    Ok(())
}

#[test]
fn revoking_access_on_the_base_branch_withholds_the_preview_difference() -> Test {
    let home = open(&RamDisk::new())?;
    let editor = reviewer(&home)?;
    let (owner, part) = edit(&editor, |w| Ok((w.insert(item(0))?, w.insert(item(9))?)))?;
    let s = inspector(&home, GrantTarget::Entity(owner.id()))?;
    let source = editor.branches().create("members")?;
    editor.branches().switch(source)?;
    edit(&editor, |w| w.relate::<Member>(part, owner))?;
    s.branches().switch(source)?;
    let base = s.pin()?;
    s.branches().switch(MAIN)?;
    let answer = s.preview(
        Run::fresh(s.principal(), Edit {}),
        |_, _| Ok(()),
        |(), p| {
            let edges = p.edge_diff_from(&base)?;
            assert_eq!(edges.len(), 1);
            detach(&editor, part, owner)?;
            Ok(edges)
        },
    );
    assert!(
        matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{answer:?}"
    );
    Ok(())
}

#[test]
fn both_diffs_follow_inherited_access_to_unchanged_rows_and_links() -> Test {
    let home = open(&RamDisk::new())?;
    let editor = reviewer(&home)?;
    let (owner, group, part) = edit(&editor, |w| {
        let owner = w.insert(item(0))?;
        let group = w.insert(item(1))?;
        let part = w.insert(item(2))?;
        w.relate::<Member>(part, group)?;
        Ok((owner, group, part))
    })?;
    let s = inspector(&home, GrantTarget::Entity(owner.id()))?;
    let b = editor.branches();
    let source = b.create("include")?;
    b.switch(source)?;
    edit(&editor, |w| w.relate::<Member>(group, owner))?;
    b.switch(MAIN)?;
    let base = s.pin()?;
    assert!(!base.exists(part)?);
    let review = s.branches().review(ReviewTarget::Merge(source))?;
    let foreign = editor.pin()?;
    let candidate = review.with_candidate(|p| {
        assert!(matches!(p.diff_from(&foreign), Err(ref e) if e.code() == "REL_FOREIGN_VIEW"));
        assert!(matches!(
            p.edge_diff_from(&foreign),
            Err(ref e) if e.code() == "REL_FOREIGN_VIEW"
        ));
        assert!(p.exists(part)?);
        Ok((p.diff_from(&base)?, p.edge_diff_from(&base)?))
    })?;
    b.merge_branch(source, None, None)?;
    let landed = s.pin()?;
    let rows = landed.diff_from(&base)?;
    let edges = landed.edge_diff_from(&base)?;
    assert_eq!((rows.len(), edges.len()), (2, 2));
    assert_eq!(candidate, (rows, edges));
    let source = b.create("exclude")?;
    b.switch(source)?;
    detach(&editor, group, owner)?;
    b.switch(MAIN)?;
    let review = s.branches().review(ReviewTarget::Merge(source))?;
    let lost = review.with_candidate(|p| {
        assert!(!p.exists(part)?);
        Ok((p.diff_from(&landed)?, p.edge_diff_from(&landed)?))
    })?;
    b.merge_branch(source, None, None)?;
    let now = s.pin()?;
    assert_eq!(lost, (vec![], vec![]));
    assert_eq!(
        lost,
        (now.diff_from(&landed)?, now.edge_diff_from(&landed)?)
    );
    Ok(())
}

fn adjacency(
    batch: NeighborBatch<Occurrence, Mass>,
    sources: &[Part],
) -> Result<Vec<(Part, Part, u64)>, Error> {
    assert!(!batch.truncated());
    let mut pairs = Vec::new();
    for &source in sources {
        for &target in batch.for_source(source) {
            let mass = batch
                .target(target)
                .ok_or_else(|| Error::not_found_entity(target.id()))?;
            pairs.push((source, target, mass.weight));
        }
    }
    let mut targets: Vec<_> = pairs.iter().map(|pair| pair.1).collect();
    targets.sort_unstable();
    targets.dedup();
    assert_eq!(batch.unique_targets(), targets);
    Ok(pairs)
}

#[test]
fn disclosed_batches_partition_and_deltas_match_landing_with_or_without_a_hidden_member() -> Test {
    let home = open(&RamDisk::new())?;
    let s = reviewer(&home)?;
    let reader = inspector(&home, GrantTarget::Scope(ScopeKey::DEFAULT))?;
    let (owner, part, removed) = edit(&s, |w| {
        let owner = w.insert(item(1))?;
        let part = w.insert(item(2))?;
        let removed = w.insert(item(3))?;
        w.relate::<Member>(part, owner)?;
        w.relate::<Member>(removed, owner)?;
        Ok((owner, part, removed))
    })?;
    let b = s.branches();
    let clear = b.create("clear")?;
    b.switch(clear)?;
    let added = edit(&s, |w| {
        w.unrelate::<Member>(removed, owner)?;
        w.delete(removed)?;
        w.set(part, Occurrence::WEIGHT, 8)?;
        let added = w.insert(item(4))?;
        w.relate::<Member>(added, owner)?;
        Ok(added)
    })?;
    let private = b.create("private")?;
    b.switch(private)?;
    let hidden = edit(&s, |w| {
        let hidden = w.insert(item(99))?;
        w.relate::<Member>(hidden, owner)?;
        Ok(hidden)
    })?;
    b.switch(MAIN)?;
    edit(&s, |w| w.set(owner, Occurrence::WEIGHT, 5))?;
    withdraw(&home, &reader, hidden)?;
    let base = reader.pin()?;
    let members = [part, removed, added, hidden];
    macro_rules! inspect {
        ($pin:expr) => {{
            let out = $pin.neighbors_many::<Member, Mass>(&members, 2)?;
            let incoming = $pin.neighbors_in_many::<Member, Mass>(&[owner], 2)?;
            let rows = $pin
                .partition::<Occurrence>(ScopeKey::DEFAULT)?
                .iter()
                .map(|r| {
                    let row = r.decode()?;
                    Ok((r.id()?, row.weight, row.transform))
                })
                .collect::<Result<Vec<_>, Error>>()?;
            (
                adjacency(out, &members)?,
                adjacency(incoming, &[owner])?,
                rows,
                $pin.diff_from(&base)?,
                $pin.edge_diff_from(&base)?,
            )
        }};
    }
    let before = (
        b.list("")?,
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        worth_query_ops::OpsHome::new(&home).memo_stats()?,
    );
    let inspect_branch = |source| {
        let review = reader.branches().review(ReviewTarget::Merge(source))?;
        review.with_candidate(|p| Ok(inspect!(p)))
    };
    let candidate = inspect_branch(private)?;
    assert_eq!(candidate, inspect_branch(clear)?);
    assert_eq!(
        before,
        (
            b.list("")?,
            worth_query_ops::OpsHome::new(&home).media_counters().writes,
            worth_query_ops::OpsHome::new(&home).memo_stats()?
        )
    );
    assert_eq!(base.commit(), s.pin()?.commit());
    let (out, incoming, rows, changes, links) = &candidate;
    assert_eq!(*out, [(part, owner, 5), (added, owner, 5)]);
    let mut expected = [(owner, part, 8), (owner, added, 4)];
    expected.sort_unstable();
    assert_eq!(*incoming, expected);
    let mut expected = [(owner, 5, 3), (part, 8, 3), (added, 4, 3)];
    expected.sort_unstable();
    assert_eq!(*rows, expected);
    assert_eq!(changes.len(), 3);
    for (id, kind) in [
        (added, ChangeKind::Inserted),
        (removed, ChangeKind::Removed),
        (
            part,
            ChangeKind::Updated {
                fields: vec![Occurrence::WEIGHT.id()],
            },
        ),
    ] {
        assert!(changes
            .iter()
            .any(|c| c.entity == id.id() && c.kind == kind));
    }
    assert_eq!(links.len(), 2);
    for (id, kind) in [
        (added, EdgeChangeKind::Added),
        (removed, EdgeChangeKind::Removed),
    ] {
        assert!(links
            .iter()
            .any(|e| e.from == id.id() && e.to == owner.id() && e.kind == kind));
    }
    b.merge_branch(private, None, None)?;
    assert!(s.pin()?.exists(hidden)?);
    let landed = reader.pin()?;
    assert_eq!(candidate, inspect!(landed));
    Ok(())
}
