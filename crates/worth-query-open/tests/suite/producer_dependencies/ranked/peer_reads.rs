use super::*;

#[test]
fn catching_a_same_stage_self_read_cannot_publish_a_default() {
    let home =
        worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Entry::ACCOUNT, 1, |account: EntityRef<Account>| {
                worth_query_decl::lowering::Footprint::Keys(vec![account.id().slot()])
            })
            .bind_producer::<Posted>(|r, id| {
                let _ = r.earlier().output::<Posted>(id);
                Ok(0)
            })
            .bind_producer::<Statement>(|_, _| Ok(Vec::new()))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", EDITOR);
    let refused = home
        .session(who)
        .unwrap()
        .act(Run::fresh(who, Write {}), |d, _| {
            let account = d.insert(Account { number: 1 })?;
            d.insert(entry(account, 1, 2))
        });
    assert!(matches!(
        refused,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
}

#[test]
fn authored_peer_fields_obey_the_same_rank_boundary() {
    let home =
        worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Entry::ACCOUNT, 1, |account: EntityRef<Account>| {
                worth_query_decl::lowering::Footprint::Keys(vec![account.id().slot()])
            })
            .bind_producer::<Posted>(|r, id| {
                let source = r.read_field(id, Entry::CARRY)?.unwrap_or(id);
                Ok(r.read_field(source, Entry::AMOUNT)?)
            })
            .bind_producer::<Statement>(|_, _| Ok(Vec::new()))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let ((a, b), _) = session
        .act(Run::fresh(who, Write {}), |d, _| {
            let account = d.insert(Account { number: 1 })?;
            let a = d.insert(entry(account, 1, 2))?;
            let b = d.insert(entry(account, 2, 3))?;
            d.set(b, Entry::CARRY, Some(a))?;
            Ok((a, b))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(session.pin().unwrap().output::<Posted>(b).unwrap(), Some(2));
    let refused = session.act(Run::fresh(who, Write {}), |d, _| {
        d.set(a, Entry::CARRY, Some(b))
    });
    assert!(matches!(
        refused,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
}
