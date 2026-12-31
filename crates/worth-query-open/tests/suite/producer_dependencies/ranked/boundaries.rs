mod previews;
use super::{
    config, open, principal, Account, Entry, Ledger, LedgerOp, Link, Posted, Statement, Write,
    EDITOR,
};
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthProducer};
use worth_query_host::{Acted, Error, Home, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(Clone, Copy)]
enum Peer {
    Exists,
    Out,
    In,
}

fn cross_boundary(read: Peer) {
    let home =
        worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Entry::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_producer::<Posted>(move |r, id| {
                if let Some(target) = r.read_field(id, Entry::CARRY)? {
                    let visible = match read {
                        Peer::Exists => r.exists(target)?,
                        Peer::Out => r.outgoing::<Link>(id)?.contains(&target),
                        Peer::In => r.incoming::<Link>(id)?.contains(&target),
                    };
                    return Ok(u64::from(visible));
                }
                Ok(0)
            })
            .bind_producer::<Statement>(|_, _| Ok(Vec::new()))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let mut ops = vec![
        LedgerOp::InsertAccount { number: 1 },
        LedgerOp::InsertEntryOnLastAccount {
            position: 10,
            amount: 1,
            carry_last: false,
        },
        LedgerOp::InsertEntryOnLastAccount {
            position: 5,
            amount: 1,
            carry_last: false,
        },
        LedgerOp::SetCarryLastToPrev,
    ];
    match read {
        Peer::Out => ops.push(LedgerOp::RelateLastPair { reverse: false }),
        Peer::In => ops.push(LedgerOp::RelateLastPair { reverse: true }),
        Peer::Exists => {}
    }
    let (out, _) = session
        .act(Run::fresh(Write {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (subject, other) = (out.entries[0], out.entries[1]);
    let pin = session.pin().unwrap();
    assert_eq!(pin.output::<Posted>(subject).unwrap(), Some(1));
    let moved = session.act(Run::fresh(Write::one(LedgerOp::SetPosition {
        entry: other,
        position: 20,
    })));
    assert!(
        matches!(
            moved,
            Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{moved:?}"
    );
}

#[test]
fn existence_tracks_the_peers_rank() {
    cross_boundary(Peer::Exists);
}
#[test]
fn outgoing_links_cannot_cross_a_forward_rank() {
    cross_boundary(Peer::Out);
}
#[test]
fn incoming_links_cannot_cross_a_forward_rank() {
    cross_boundary(Peer::In);
}

// Same persisted names and field layouts, opposite stage order.
#[derive(WorthProducer)]
#[worth(name = "ledger.posted", subject = Entry, output = u64, rank = Entry::POSITION, owner = Entry::ACCOUNT, uses(Amounts), reads(Entry::{AMOUNT, CARRY}))]
pub struct Balance;
#[derive(WorthProducer)]
#[worth(name = "ledger.statement", subject = Entry, output = Vec<u64>, rank = Entry::POSITION, owner = Entry::ACCOUNT, reads(Entry::AMOUNT))]
pub struct Amounts;

worth_program! {
    pub struct Reversed;
    name: "ledger.program",




    declare: [Account, Entry, Balance, Amounts, Write, Link],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn reversed(disk: &RamDisk) -> Result<Home<Reversed>, Error> {
    worth_query_open::HomeBuilder::<Reversed>::new(RamMedia::new(disk), config())
        .bind_footprint(Entry::POSITION, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_producer::<Balance>(|r, id| {
            // The reader is declared first. Catching a blocked read must
            // never turn the temporary zero into its committed value.
            Ok(r.output::<Amounts>(id)
                .unwrap_or_default()
                .unwrap_or_default()
                .iter()
                .sum())
        })
        .bind_producer::<Amounts>(|r, id| Ok(vec![r.read_field(id, Entry::AMOUNT)?]))
        .open()
        .map(|(home, _)| home)
}

#[test]
fn a_caught_pending_output_still_waits_for_its_producer() {
    let home = reversed(&RamDisk::new()).unwrap();
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let (out, _) = session
        .act(Run::fresh(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 10,
                    amount: 7,
                    carry_last: false,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let id = out.entries[0];
    assert_eq!(
        session.pin().unwrap().output::<Balance>(id).unwrap(),
        Some(7)
    );
    session
        .act(Run::fresh(Write::one(LedgerOp::SetAmount {
            entry: id,
            amount: 9,
        })))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        session.pin().unwrap().output::<Balance>(id).unwrap(),
        Some(9)
    );
}

#[test]
fn persisted_stages_cannot_be_reversed_on_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk, 1);
    let who = principal(&home, "writer", EDITOR);
    home.session(who)
        .unwrap()
        .act(Run::fresh(Write {
            ops: worth_query_decl::BoundedVec::new(vec![
                LedgerOp::InsertAccount { number: 1 },
                LedgerOp::InsertEntryOnLastAccount {
                    position: 10,
                    amount: 7,
                    carry_last: false,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    assert!(
        matches!(reversed(&disk), Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible index or derived declarations"))
    );
    drop(open(&disk, 1));
}
