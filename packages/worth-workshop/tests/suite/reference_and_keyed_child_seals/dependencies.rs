use super::*;

#[test]
fn linked_dependencies_follow_retargets_candidates_and_cold_edits() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = member(&home, true)?;
    let who = s.principal();
    let id = definition(&s)?;
    let (a, b) = edit(&s, |d| {
        d.in_scope(catalog());
        Ok((
            d.insert(Bundle {
                manifest: 3,
                revision: 1,
                internal: 9,
            })?,
            d.insert(Bundle {
                manifest: 7,
                revision: 1,
                internal: 8,
            })?,
        ))
    })?;
    let output = |s: &Session<Parts>| s.pin()?.output::<Geometry>(id);
    assert_eq!(output(&s)?, Some(0));
    edit(&s, |d| d.relate::<Plugin>(id, a))?;
    assert_eq!(output(&s)?, Some(3));
    // A different public field on the same target is outside the declaration.
    assert!(matches!(
        edit(&s, |d| d.set(id, Definition::SLUG, 2)),
        Err(Error::ReleaseUnavailable)
    ));
    edit(&s, |d| {
        d.unrelate::<Plugin>(id, a)?;
        d.relate::<Plugin>(id, b)
    })?;
    assert_eq!(output(&s)?, Some(7));
    edit(&s, |d| d.set(b, Bundle::MANIFEST, 11))?;
    assert_eq!(output(&s)?, Some(11));
    let supplier = member(&home, false)?;
    assert!(supplier.pin()?.row(b).is_err());
    assert_eq!(output(&supplier)?, Some(11));
    let grant = worth_query_host::grant_named(b"temporary-catalog");
    let target = GrantTarget::Scope(catalog());
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            grant,
            supplier.principal(),
            Rights::of(&[Ability::Read]),
            target,
        ))
    })?;
    assert_eq!(supplier.pin()?.row(b)?.internal, 8);
    home.govern(|tx| tx.revoke(target, grant))?;
    assert!(supplier.pin()?.row(b).is_err());
    assert_eq!(output(&supplier)?, Some(11));
    drop(supplier);
    let fork = s.branches().create("plugin")?;
    s.branches().switch(fork)?;
    edit(&s, |d| {
        d.unrelate::<Plugin>(id, b)?;
        d.relate::<Plugin>(id, a)
    })?;
    s.branches().switch(MAIN)?;
    edit(&s, |d| d.set(a, Bundle::MANIFEST, 13))?;
    let review = s.branches().review(fork)?;
    assert_eq!(
        review.with_candidate(|p| p.output::<Geometry>(id))?,
        Some(13)
    );
    assert_eq!(output(&s)?, Some(11));
    s.branches().merge_branch(fork, None, None)?;
    assert_eq!(output(&s)?, Some(13));
    home.checkpoint()?;
    drop((s, home));
    disk.crash();
    let home = open(&disk)?;
    let s = home.session(who)?;
    edit(&s, |d| d.set(a, Bundle::MANIFEST, 23))?;
    assert_eq!(output(&s)?, Some(23));
    edit(&s, |d| d.unrelate::<Plugin>(id, a))?;
    assert_eq!(output(&s)?, Some(0));
    let removal = s.pin()?.commit();
    s.branches().revert_commit(removal)?;
    assert_eq!(output(&s)?, Some(23));
    Ok(())
}
