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
    let refused = home.session(who).unwrap().act(Run::fresh(Write {
        ops: worth_query_decl::BoundedVec::new(vec![
            LedgerOp::InsertAccount { number: 1 },
            LedgerOp::InsertEntryOnLastAccount {
                position: 1,
                amount: 2,
                carry_last: false,
            },
        ])
        .unwrap(),
    }));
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
    let (out, _) = session
        .act(Run::fresh(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 1,
                    amount: 2,
                    carry_last: false,
                },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 2,
                    amount: 3,
                    carry_last: true,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (a, b) = (out.entries[0], out.entries[1]);
    assert_eq!(session.pin().unwrap().output::<Posted>(b).unwrap(), Some(2));
    let refused = session.act(Run::fresh(Write::one(LedgerOp::SetCarry {
        entry: a,
        carry: Some(b),
    })));
    assert!(matches!(
        refused,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
}
