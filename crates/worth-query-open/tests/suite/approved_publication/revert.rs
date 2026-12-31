use super::*;
#[test]
fn approval_protection_routes_revert_through_an_approved_branch() {
    use worth_query_host::SnapshotRead;
    let w = Release::new();
    w.advance(2);
    let b = w.actor.branches();
    let policy = b.protection(MAIN).unwrap().policy().unwrap();
    // A policy asking for approvals cannot be installed with direct writes open.
    let invalid = worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .protect(MAIN, BranchProtection::open().governed_by(policy));
    assert!(
        matches!(invalid.map_err(worth_query_runtime::error_into_inner),Err(worth_query_runtime::ErrorInner::Relational(e)) if matches!(*e,worth_relational::Error::ApprovalsBypassed(_)))
    );
    let id = w.actor.pin().unwrap().commit();
    let staged = || {
        b.review_revert(id)
            .unwrap()
            .inspect(|v| Ok(v.view(w.rows[2])?.amount))
            .unwrap()
    };
    let names = b.list("").unwrap();
    let (shown, value) = staged();
    assert_eq!(value, 0);
    assert_eq!(b.list("").unwrap(), names);
    assert!(
        matches!(b.land_revert(shown),Err(ref __e) if __e.code() == "AUTHZ_DIRECT_WRITE_FORBIDDEN")
    );
    assert_eq!(w.actor.pin().unwrap().commit(), id);
    let work = b.create("repair").unwrap();
    b.switch(work).unwrap();
    assert!(b.land_revert(staged().0).unwrap().changed());
    b.switch(MAIN).unwrap();
    assert_eq!(w.actor.pin().unwrap().view(w.rows[2]).unwrap().amount, 7);
    let merge = b.review(work).unwrap();
    w.reviewer.branches().approve(merge.proposal()).unwrap();
    b.merge_branch(work, Some(merge.digest()), None).unwrap();
    assert_eq!(w.actor.pin().unwrap().view(w.rows[2]).unwrap().amount, 0);
}
