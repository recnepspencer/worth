//! Two optional relations with the same endpoints cannot stand in for one another.
use super::*;
use worth_query_host::{LandingOutcome, SnapshotRead};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "parts.selection")]
pub struct Selection {
    #[worth(link = Selected)]
    pub selected: Option<EntityRef<Bundle>>,
    #[worth(link = Fallback)]
    pub fallback: Option<EntityRef<Bundle>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "parts.selected", from = Selection, to = Bundle, max_out = 1)]
pub struct Selected;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "parts.fallback", from = Selection, to = Bundle, max_out = 1)]
pub struct Fallback;

#[test]
fn a_resolved_clear_cannot_publish_the_other_branches_replacement_edge() -> Test {
    let home = open(&RamDisk::new())?;
    let s = member(&home, true)?;
    let bundle = |manifest| Bundle {
        manifest,
        internal: 0,
        revision: 1,
    };
    let (id, a, b) = edit(&s, |d| {
        Ok((
            d.insert(Selection {
                selected: None,
                fallback: None,
            })?,
            d.insert(bundle(1))?,
            d.insert(bundle(2))?,
        ))
    })?;
    edit(&s, |d| d.set(id, Selection::SELECTED, Some(a)))?;
    assert!(s.pin()?.edge::<Selected>(id, a)?);
    assert!(!s.pin()?.edge::<Fallback>(id, a)?);
    let birth = s.pin()?.commit();
    let branches = s.branches();
    let fork = branches.create("cleared")?;
    branches.switch(fork)?;
    edit(&s, |d| d.set(id, Selection::SELECTED, None))?;
    branches.switch(MAIN)?;
    edit(&s, |d| d.set(id, Selection::SELECTED, Some(b)))?;
    let replacement = s.pin()?.commit();
    let undo = branches.create("reverts")?;
    branches.switch(undo)?;
    assert!(branches.revert_commit(birth).is_err());
    assert_eq!(s.pin()?.commit(), replacement);
    assert_eq!(s.pin()?.row(id)?.selected, Some(b));
    assert!(s.pin()?.edge::<Selected>(id, b)?);
    branches.revert_commit(replacement)?;
    assert_eq!(s.pin()?.row(id)?.selected, Some(a));
    assert!(s.pin()?.edge::<Selected>(id, a)?);
    assert!(!s.pin()?.edge::<Selected>(id, b)?);
    branches.switch(MAIN)?;
    let mut review = branches.review(worth_query_host::ReviewTarget::Merge(fork))?;
    let [conflict] = review.conflicts() else {
        return Err("expected one pointer conflict".into());
    };
    assert_eq!(conflict.matches_field(Selection::SELECTED), Some(id));
    let conflict = conflict.clone();
    review.resolve(&conflict, Side::Source)?;
    review.with_candidate(|p| {
        assert_eq!(p.row(id)?.selected, None);
        assert!(!p.edge::<Selected>(id, b)?);
        Ok(())
    })?;
    assert!(matches!(
        review.commit(None, None)?,
        LandingOutcome::Landed { .. }
    ));
    assert_eq!(s.pin()?.row(id)?.selected, None);
    assert!(!s.pin()?.edge::<Selected>(id, a)?);
    assert!(!s.pin()?.edge::<Selected>(id, b)?);
    Ok(())
}
