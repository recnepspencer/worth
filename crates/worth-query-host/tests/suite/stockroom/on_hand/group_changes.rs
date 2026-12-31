use super::*;

#[test]
fn moves_deletes_and_tied_posts_are_deterministic_after_merge_and_reopen() -> Result<(), Error> {
    for workers in [1, 2, 8] {
        for reverse in [false, true] {
            let disk = RamDisk::new();
            let home = open(&disk, workers)?;
            let (s, owner) = setup(&home)?;
            let who = s.principal();
            let at = worth_query_decl::GroupRef::<ByBin>::new(owner, (7,));
            let moved = insert(&s, owner, 90, i64::MIN)?;
            let deleted = insert(&s, owner, 91, i64::MAX)?;
            assert_eq!(
                s.pin()?.reduced::<OnHand>(&at)?,
                Reduced::Complete(ExactSum::of(i64::MIN).combine(&ExactSum::of(i64::MAX)))
            );
            s.act::<Post, _>(Run::Fresh, who, None, |d| {
                d.set(moved, Movement::BIN, 8)?;
                d.delete(deleted)
            })?
            .executed()?;
            assert_eq!(
                s.pin()?.reduced::<OnHand>(&at)?,
                Reduced::Complete(ExactSum::empty())
            );
            assert_eq!(
                s.pin()?
                    .reduced::<OnHand>(&worth_query_decl::GroupRef::<ByBin>::new(owner, (8,)))?,
                Reduced::Complete(ExactSum::of(i64::MIN))
            );
            let branches = s.branches();
            let side = branches.create("side")?;
            let a = insert(&s, owner, 2, 4)?;
            branches.switch(side)?;
            let b = insert(&s, owner, 2, 5)?;
            insert(&s, owner, 1, -1)?;
            let source = if reverse {
                MAIN
            } else {
                branches.switch(MAIN)?;
                side
            };
            let review = branches.review(source)?;
            branches.ref_transaction()?.land(review, None)?;
            let check = |s: &Session<Inventory>| -> Result<(), Error> {
                let pin = s.pin()?;
                assert_eq!(
                    pin.reduced::<Last>(&at)?,
                    Reduced::Complete(Latest(Some(if a.id() > b.id() { 4 } else { 5 })))
                );
                assert_eq!(
                    pin.reduced::<OnHand>(&at)?,
                    Reduced::Complete(
                        ExactSum::of(4)
                            .combine(&ExactSum::of(5))
                            .combine(&ExactSum::of(-1))
                    )
                );
                assert_eq!(pin.produced::<BelowReorder>(owner)?, Some(false));
                Ok(())
            };
            check(&s)?;
            home.checkpoint()?;
            drop(s);
            drop(home);
            let home = open(&disk, workers)?;
            let s = home.session(who)?;
            if reverse {
                s.branches().switch(side)?;
            }
            check(&s)?;
        }
    }
    Ok(())
}

#[test]
fn open_refuses_an_unlawful_summary() {
    assert!(matches!(
        Home::<Invalid>::builder(RamMedia::new(&RamDisk::new()), config()).open(),
        Err(Error::UnlawfulSummary {
            reduction: "stock.unlawful",
            ..
        })
    ));
}
