use super::*;

#[test]
fn catching_a_same_stage_self_read_cannot_publish_a_default() {
    let home = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Entry::ACCOUNT, |account: EntityRef<Account>| {
            worth_query_decl::Footprint::Keys(vec![account.id().slot()])
        })
        .produce::<Posted>(|r, id| {
            let _ = r.earlier().output::<Posted>(id);
            Ok(0)
        })
        .produce::<Statement>(|_, _| Ok(Vec::new()))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let refused = home
        .session(who)
        .unwrap()
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            d.insert(entry(account, 1, 2))
        });
    assert!(matches!(
        refused,
        Err(Error::ProducerDefect {
            defect: worth_query_host::ProducerDefect::OutOfOrder,
            ..
        })
    ));
}

#[test]
fn authored_peer_fields_obey_the_same_rank_boundary() {
    let home = Home::<Ledger>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Entry::ACCOUNT, |account: EntityRef<Account>| {
            worth_query_decl::Footprint::Keys(vec![account.id().slot()])
        })
        .produce::<Posted>(|r, id| {
            let source = r.field(id, Entry::CARRY)?.unwrap_or(id);
            Ok(r.field(source, Entry::AMOUNT)?)
        })
        .produce::<Statement>(|_, _| Ok(Vec::new()))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let ((a, b), _) = session
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            let account = d.insert(Account { number: 1 })?;
            let a = d.insert(entry(account, 1, 2))?;
            let b = d.insert(entry(account, 2, 3))?;
            d.set(b, Entry::CARRY, Some(a))?;
            Ok((a, b))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        session.pin().unwrap().produced::<Posted>(b).unwrap(),
        Some(2)
    );
    let refused =
        session.act::<Write, _>(Run::Fresh, who, None, |d| d.set(a, Entry::CARRY, Some(b)));
    assert!(matches!(
        refused,
        Err(Error::ProducerDefect {
            defect: worth_query_host::ProducerDefect::OutOfOrder,
            ..
        })
    ));
}
