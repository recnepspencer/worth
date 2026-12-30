//! A payment and its invoice are independently edited subjects of one book.
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::lean_vectors::{definition, items, numbers};
const MODEL: &str = include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean");
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthKey,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
    WorthSchema,
};
use worth_query_host::{Acted, Error, Home, NamePlan, RamDisk, RamMedia, ReferenceBreach, Run};

#[derive(WorthSchema)]
#[worth(entity = "ledger.book")]
pub struct Book {
    pub year: u64,
}
#[derive(WorthSchema)]
#[worth(entity="ledger.invoice",disclosed_with=Book,via=book)]
pub struct Invoice {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub cents: u64,
}
#[derive(WorthSchema)]
#[worth(entity="ledger.payment",disclosed_with=Book,via=book)]
pub struct Payment {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub active: bool,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(key="ledger.number",version=1,life=owner)]
pub struct Number(u64);

#[derive(WorthSchema)]
#[worth(entity="ledger.entry",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Entry {
    pub book: EntityRef<Book>,
    pub cents: u64,
    #[worth(link=SettledBy)]
    pub payment: EntityRef<Settlement>,
}
#[derive(WorthSchema)]
#[worth(entity="ledger.settlement",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Settlement {
    pub book: EntityRef<Book>,
    #[worth(link=Settles)]
    pub entry: EntityRef<Entry>,
}

#[derive(WorthSchema)]
#[worth(relation="ledger.settled_by",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct SettledBy;
#[derive(WorthSchema)]
#[worth(relation="verification.posted",from=Entry,to=Settlement,max_out=1,on_delete=block)]
pub struct Posted;
#[derive(WorthSchema)]
#[worth(relation="ledger.settles",from=Settlement,to=Entry,max_out=1,on_delete=block)]
pub struct Settles;
#[derive(WorthSchema)]
#[worth(entity = "ledger.period")]
pub struct Period {
    #[worth(public_projection)]
    pub closed: bool,
}
#[derive(WorthSchema)]
#[worth(relation="ledger.in_period",from=Invoice,to=Period,max_out=1,cross_context)]
pub struct InPeriod;
#[derive(WorthProducer)]
#[worth(producer="ledger.invoice_writer",evaluation=fresh,required,reads(Invoice),linked(InPeriod, Period::CLOSED),emits(Entry,Posted),targets(Settlement),output=u64)]
pub struct PostInvoice;
#[derive(WorthProducer)]
#[worth(producer="ledger.payment_writer",evaluation=fresh,required,reads(Payment),emits(Settlement),targets(Entry),output=u64)]
pub struct PostPayment;
#[derive(WorthAction)]
#[worth(
    action = "ledger.edit",
    writes(Book, Invoice, Payment, Period, InPeriod)
)]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(query="ledger.entries",from=Entry,public,order_by(cents),limit=100)]
pub struct Entries;
worth_program! {
    pub struct Ledger;
    name:"ledger.home",entities:[Book,Invoice,Payment,Entry,Settlement,Period],relations:[SettledBy,Settles,InPeriod,Posted],
    producers:[PostInvoice,PostPayment],actions:[Edit],queries:[Entries],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn open(disk: &RamDisk) -> Home<Ledger> {
    with_workers(disk, 0)
}
fn with_workers(disk: &RamDisk, workers: usize) -> Home<Ledger> {
    use worth_query_host::ExecutionRequestPolicy;
    let policy = std::num::NonZeroUsize::new(workers).map_or(
        ExecutionRequestPolicy::Serial,
        ExecutionRequestPolicy::Automatic,
    );
    Home::<Ledger>::builder(RamMedia::new(disk), config().workers(policy))
        .produce_rows::<PostInvoice, Invoice>(|reads, invoice, rows| {
            let n = reads.field(invoice, Invoice::NUMBER)?;
            let cents = reads.field(invoice, Invoice::CENTS)?;
            let closed = reads
                .linked_field::<InPeriod, _, _>(invoice, Period::CLOSED)?
                .unwrap_or(false);
            let payment = rows
                .target::<Settlement>(Number(n + u64::from(closed)))?
                .into();
            let entry = rows.put(Number(n), NewEntry { cents, payment })?;
            let posted = rows.target::<Settlement>(Number(n + u64::from(cents == 0)))?;
            rows.link::<Posted>(entry.into(), posted.into())?;
            Ok(cents)
        })
        .produce_rows::<PostPayment, Payment>(|reads, payment, rows| {
            let n = reads.field(payment, Payment::NUMBER)?;
            if reads.field(payment, Payment::ACTIVE)? {
                let entry = rows.target::<Entry>(Number(n))?.into();
                rows.put(Number(n), NewSettlement { entry })?;
            }
            Ok(n)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn linked_ledger_survives_a_subject_transfer_and_refuses_cold_competition() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, first, invoice), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let invoice = d.insert(Invoice {
                book,
                number: 1,
                cents: 54,
            })?;
            let first = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((book, first, invoice))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let id = pin.query(Entries).unwrap().rows()[0].id().unwrap();
    let payment = pin.get(id).unwrap().unwrap().payment;
    let back = pin.get(payment).unwrap().unwrap().entry;
    assert_eq!(back, id);
    let vertices = [id.id(), payment.id()];
    let edges = [pin.get(id).unwrap().unwrap().payment.id(), back.id()]
        .map(|to| vertices.iter().position(|&v| v == to).unwrap() as u64);
    assert_eq!(edges.as_slice(), numbers(definition(MODEL, "bindVector")));
    assert!(pin.edge::<Settles>(payment, id).unwrap());
    assert!(pin.edge::<SettledBy>(id, payment).unwrap());
    assert!(pin.edge::<Posted>(id, payment).unwrap());
    let head = pin.commit();
    drop(pin);
    drop(s);
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let dispute = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(first, Payment::ACTIVE, false)
    });
    assert!(
        matches!(dispute.as_ref().err(), Some(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.row=="ledger.entry" && b.field=="payment" && b.subject==invoice.id()),
        "{:?}",
        dispute.err()
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let duplicate = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Payment {
            book,
            number: 1,
            active: true,
        })
    });
    assert!(matches!(
        duplicate,
        Err(Error::ContestedKey {
            row: "ledger.settlement",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
    let broken = s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(invoice, Invoice::CENTS, 0));
    assert!(
        matches!(broken,Err(Error::BrokenReference(b)) if b.subject==invoice.id() && b.field=="verification.posted" && b.breach==ReferenceBreach::Missing)
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    let missing = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(invoice, Invoice::NUMBER, 2)
    });
    assert!(
        matches!(missing,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Missing && b.subject==invoice.id() && b.field=="payment")
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(first, Payment::ACTIVE, false)?;
        d.insert(Payment {
            book,
            number: 1,
            active: true,
        })
    })
    .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.get(id).unwrap().unwrap().payment, payment);
    assert!(pin.edge::<SettledBy>(id, payment).unwrap());
    assert!(pin.edge::<Posted>(id, payment).unwrap());
    assert!(pin.edge::<Settles>(payment, id).unwrap());
}

#[test]
fn two_dirty_subjects_have_no_race_winner() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let head = s.pin().unwrap().commit();
    let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        let book = d.insert(Book { year: 2026 })?;
        d.insert(Invoice {
            book,
            number: 1,
            cents: 54,
        })?;
        for _ in 0..2 {
            d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
        }
        Ok(())
    });
    assert!(matches!(
        result,
        Err(Error::ContestedKey {
            row: "ledger.settlement",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn reference_cohort_trace() {
    use std::fmt::Write;
    let home = open(&RamDisk::new());
    let who = principal(&home, "trace", OWNER);
    let session = home.session(who).unwrap();
    let mut recorded = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [",
    );
    for (i, op) in ["start", "missing", "pair"].into_iter().enumerate() {
        if i > 0 {
            let result = session.act::<Edit, _>(Run::Fresh, who, None, |d| {
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: 1,
                    cents: 54,
                })?;
                if op == "pair" {
                    d.insert(Payment {
                        book,
                        number: 1,
                        active: true,
                    })?;
                }
                Ok(())
            });
            if op == "missing" {
                assert!(matches!(result, Err(Error::BrokenReference(_))));
            } else {
                result.unwrap();
            }
            recorded.push(',');
        }
        let pin = session.pin().unwrap();
        let entries = pin.query(Entries).unwrap();
        let mut visible = entries.rows().len();
        let mut paired = false;
        if let Some(entry) = entries.rows().first() {
            let id = entry.id().unwrap();
            let payment = pin.get(id).unwrap().unwrap().payment;
            if let Some(row) = pin.get(payment).unwrap() {
                visible += 1;
                paired = row.entry == id
                    && pin.edge::<SettledBy>(id, payment).unwrap()
                    && pin.edge::<Settles>(payment, id).unwrap();
            }
        }
        write!(recorded,r##"
    {{ "#meta": {{ "index": {i} }}, "op": "{op}", "visible": {{ "#bigint": "{visible}" }}, "paired": {paired} }}"##).unwrap();
    }
    recorded.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/reference_cohort.itf.json"
    );
    if std::env::var("WORTH_BLESS_TRACES").as_deref() == Ok("1") {
        std::fs::write(path, &recorded).unwrap();
    }
    assert_eq!(recorded, std::fs::read_to_string(path).unwrap());
}

#[test]
fn disclosure_twins_foreign_keys_are_absent() {
    use crate::suite::fixture::{grant, Held, Seen, EDITED_ELSEWHERE};
    use worth_query_host::{GrantTarget, Pace};
    let world = |hidden_number| {
        let disk = RamDisk::new();
        let home = open(&disk);
        let admin = principal(&home, "admin", OWNER);
        let who = principal(&home, "reader", OWNER);
        let hidden = EDITED_ELSEWHERE[0];
        grant(&home, ("hidden", admin), OWNER, GrantTarget::Scope(hidden));
        let s = home.session(who).unwrap();
        let mut live = Held::new(s.live(Entries, Pace::immediate()).unwrap());
        assert_eq!(live.poll(), Seen::Rows(0));
        home.session(admin)
            .unwrap()
            .act::<Edit, _>(Run::Fresh, admin, None, |d| {
                d.in_scope(hidden);
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: hidden_number,
                    cents: 19,
                })?;
                d.insert(Payment {
                    book,
                    number: hidden_number,
                    active: true,
                })
            })
            .unwrap();
        assert_eq!(live.poll(), Seen::Quiet);
        let head = s.pin().unwrap().commit();
        let attempt = |count| {
            s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                let book = d.insert(Book { year: 2026 })?;
                d.insert(Invoice {
                    book,
                    number: 9,
                    cents: 54,
                })?;
                for _ in 0..count {
                    d.insert(Payment {
                        book,
                        number: 9,
                        active: true,
                    })?;
                }
                Ok(())
            })
        };
        let missing = attempt(0);
        let Some(Error::BrokenReference(refusal)) = missing.as_ref().err() else {
            panic!("missing expected")
        };
        assert_eq!(refusal.breach, ReferenceBreach::Missing);
        assert_eq!(refusal.field, "payment");
        let transcript = format!("{refusal:?}");
        let duplicate = attempt(2);
        assert!(matches!(duplicate, Err(Error::ContestedKey { .. })));
        assert_eq!(s.pin().unwrap().commit(), head);
        assert_eq!(live.poll(), Seen::Quiet);
        let pair = attempt(1);
        let claims = [pair.is_ok(), duplicate.is_ok(), missing.is_ok()];
        assert_eq!(
            claims.as_slice(),
            items(definition(MODEL, "claimsVector"))
                .into_iter()
                .map(|v| v.parse::<bool>().unwrap())
                .collect::<Vec<_>>()
        );
        pair.unwrap();
        assert_eq!(live.poll(), Seen::Rows(1));
        drop(live);
        drop(s);
        drop(home);
        let home = open(&disk);
        let s = home.session(who).unwrap();
        assert_eq!(s.pin().unwrap().query(Entries).unwrap().rows().len(), 1);
        transcript
    };
    assert_eq!(world(9), world(10));
}

#[test]
fn disclosure_twins_choose_the_visible_failure_in_either_order() {
    use crate::suite::fixture::{grant, EDITED_ELSEWHERE, SCOPE};
    use worth_query_host::{Ability, GrantTarget, MAIN};
    let world = |order: &[bool]| {
        let disk = RamDisk::new();
        let home = open(&disk);
        let admin = principal(&home, "admin", OWNER);
        let who = principal(&home, "reader", OWNER);
        let hidden = EDITED_ELSEWHERE[0];
        grant(&home, ("hidden", admin), OWNER, GrantTarget::Scope(hidden));
        let ((period, visible), _) = home
            .session(admin)
            .unwrap()
            .act::<Edit, _>(Run::Fresh, admin, None, |d| {
                let period = d.insert(Period { closed: false })?;
                let mut visible = None;
                for &shown in order {
                    d.in_scope(if shown { SCOPE } else { hidden });
                    let book = d.insert(Book { year: 2026 })?;
                    let invoice = d.insert(Invoice {
                        book,
                        number: 9,
                        cents: 54,
                    })?;
                    d.insert(Payment {
                        book,
                        number: 9,
                        active: true,
                    })?;
                    d.relate::<InPeriod>(invoice, period)?;
                    if shown {
                        visible = Some(invoice.id());
                    }
                }
                Ok((period, visible))
            })
            .and_then(Acted::executed)
            .unwrap();
        let s = home.session(who).unwrap();
        let head = s.pin().unwrap().commit();
        let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(period, Period::CLOSED, true)
        });
        assert_eq!(s.pin().unwrap().commit(), head);
        let error = result.err().unwrap();
        if let Some(id) = visible {
            assert!(
                matches!(&error,Error::BrokenReference(b) if b.subject==id && b.field=="payment" && b.breach==ReferenceBreach::Missing),
                "{error:?}"
            );
            3
        } else {
            let denial = worth_authz::Error::RowsOutOfReach {
                ability: Ability::Read,
                branch: MAIN,
                unreachable: 1,
            };
            assert!(matches!(&error,Error::Authz(e) if **e==denial), "{error:?}");
            0
        }
    };
    let model = include_str!(
        "../../../../../proofs/lean/composition/reference_cohort/CohortDisclosure.lean"
    );
    assert_eq!(
        [
            world(&[false, true]),
            world(&[true, false]),
            world(&[false, false])
        ]
        .as_slice(),
        numbers(definition(model, "disclosureVector"))
    );
}

#[test]
fn four_subjects_exchange_live_claims_in_seeded_wake_orders() {
    let mut expected = None;
    for seed in 0usize..64 {
        let home = with_workers(&RamDisk::new(), [0, 1, 2, 4, 8][seed % 5]);
        let who = principal(&home, "clerk", OWNER);
        let session = home.session(who).unwrap();
        let (pairs, created) = session
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let book = d.insert(Book { year: 2026 })?;
                let mut pairs = Vec::new();
                for number in 0..4 {
                    let invoice = d.insert(Invoice {
                        book,
                        number,
                        cents: number + 10,
                    })?;
                    let payment = d.insert(Payment {
                        book,
                        number,
                        active: true,
                    })?;
                    pairs.push((invoice, payment));
                }
                Ok(pairs)
            })
            .and_then(Acted::executed)
            .unwrap();
        let before = session.pin().unwrap();
        let ids: Vec<_> = before
            .query(Entries)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                let id = row.id().unwrap();
                (id, before.get(id).unwrap().unwrap().payment)
            })
            .collect();
        let mut order = [0usize, 1, 2, 3, 4, 5, 6, 7];
        let mut random = seed as u64;
        for end in (1..order.len()).rev() {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            order.swap(end, (random >> 32) as usize % (end + 1));
        }
        let (_, receipt) = session
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                for index in order {
                    let (invoice, payment) = pairs[index / 2];
                    let next = ((index / 2 + 1) % 4) as u64;
                    if index.is_multiple_of(2) {
                        d.set(invoice, Invoice::NUMBER, next)?;
                    } else {
                        d.set(payment, Payment::NUMBER, next)?;
                    }
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        let pin = session.pin().unwrap();
        for (n, &(entry, payment)) in ids.iter().enumerate() {
            let row = pin.get(entry).unwrap().unwrap();
            assert_eq!(row.cents, 10 + ((n + 3) % 4) as u64);
            assert_eq!(row.payment, payment);
            assert_eq!(pin.get(payment).unwrap().unwrap().entry, entry);
            assert!(pin.edge::<Posted>(entry, payment).unwrap());
            assert!(pin.edge::<Settles>(payment, entry).unwrap());
        }
        let transcript = (created.commit(), receipt.commit(), pin.commit(), ids);
        assert_eq!(
            expected.get_or_insert_with(|| transcript.clone()),
            &transcript,
            "seed {seed}"
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "ledger.roles")]
#[repr(u16)]
pub enum Role {
    Entry = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "ledger.names", entity = Entry, role = Role, split(Entry=Side))]
pub struct Names;

worth_program! {
    pub struct NamedLedger;
    name:"ledger.named",entities:[Book,Invoice,Payment,Entry,Settlement,Period],
    relations:[SettledBy,Settles,InPeriod,Posted],producers:[PostInvoice,PostPayment],
    actions:[Edit],queries:[Entries],naming:[Names],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

// The invoice amount identifies the original key. The entry amount
// distinguishes the retained row from an arrival at a vacated key.
fn named_ledger(mutual: bool) -> Home<NamedLedger> {
    Home::<NamedLedger>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<PostInvoice, Invoice>(move |reads, invoice, rows| {
            let origin = reads.field(invoice, Invoice::CENTS)?;
            let key = reads.field(invoice, Invoice::NUMBER)?;
            let payment = rows.target::<Settlement>(Number(origin))?.into();
            let entry = rows.put(
                Number(key),
                NewEntry {
                    cents: origin,
                    payment,
                },
            )?;
            if origin == 1 || mutual {
                let plan = if origin == key {
                    NamePlan::birth::<Names>(&Number(origin))
                } else {
                    NamePlan::merge_keeping(Number(origin), &[])
                };
                rows.name(entry, plan)?;
            }
            if mutual && key != origin {
                let payment = rows.target::<Settlement>(Number(origin))?.into();
                rows.put(
                    Number(4 - origin),
                    NewEntry {
                        cents: origin + 10,
                        payment,
                    },
                )?;
            }
            Ok(key)
        })
        .produce_rows::<PostPayment, Payment>(|reads, payment, rows| {
            let key = reads.field(payment, Payment::NUMBER)?;
            let origin = if reads.field(payment, Payment::ACTIVE)? {
                1
            } else {
                3
            };
            let entry = rows.target::<Entry>(Number(key))?.into();
            rows.put(Number(origin), NewSettlement { entry })?;
            Ok(key)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn a_keeper_moves_between_keys_without_moving_its_cyclic_references() {
    let home = named_ledger(false);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((invoice, payment), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let invoice = d.insert(Invoice {
                book,
                number: 1,
                cents: 1,
            })?;
            let payment = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((invoice, payment))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let id = before.query(Entries).unwrap().rows()[0].id().unwrap();
    let name = before.name_of(id.id()).unwrap().unwrap();
    let settlement = before.row(id).unwrap().payment;
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(invoice, Invoice::NUMBER, 2)?;
        d.set(payment, Payment::NUMBER, 2)
    })
    .and_then(Acted::executed)
    .unwrap();
    let after = s.pin().unwrap();
    assert_eq!(after.query(Entries).unwrap().rows()[0].id().unwrap(), id);
    assert_eq!(after.name_of(id.id()).unwrap(), Some(name));
    assert_eq!(after.row(settlement).unwrap().entry, id);
    assert!(after.edge::<SettledBy>(id, settlement).unwrap());
    let stale = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(payment, Payment::NUMBER, 1)
    });
    assert!(
        matches!(stale, Err(Error::BrokenReference(b)) if b.breach == ReferenceBreach::Missing)
    );
    assert_eq!(s.pin().unwrap().commit(), after.commit());
}

fn rename_and_refill(mutual: bool, allocation: [u64; 2]) -> (bool, Result<(), Error>) {
    let home = named_ledger(mutual);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (mut pairs, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let mut pairs = Vec::new();
            for number in allocation {
                let invoice = d.insert(Invoice {
                    book,
                    number,
                    cents: number,
                })?;
                let payment = d.insert(Payment {
                    book,
                    number,
                    active: number == 1,
                })?;
                pairs.push((number, invoice, payment));
            }
            Ok(pairs)
        })
        .and_then(Acted::executed)
        .unwrap();
    pairs.sort_by_key(|p| p.0);
    let sibling_first = pairs[1].1.id() < pairs[0].1.id();
    let before = s.pin().unwrap();
    let old: Vec<_> = before
        .query(Entries)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect();
    assert_eq!(old.len(), 2);
    let moved = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            for &(number, invoice, payment) in &pairs {
                let target = if number == 1 || mutual { number + 1 } else { 1 };
                d.set(invoice, Invoice::NUMBER, target)?;
                d.set(payment, Payment::NUMBER, target)?;
            }
            Ok(())
        })
        .and_then(Acted::executed);
    if let Err(error) = moved {
        return (sibling_first, Err(error));
    }
    let after = s.pin().unwrap();
    let current: Vec<_> = after
        .query(Entries)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect();
    assert_eq!(current.len(), if mutual { 4 } else { 2 });
    for (i, &id) in old.iter().enumerate() {
        let settlement = before.row(id).unwrap().payment;
        assert_eq!(after.row(settlement).unwrap().entry, current[i]);
        assert!(after.edge::<SettledBy>(current[i], settlement).unwrap());
        if i == 0 || mutual {
            assert_eq!(current[i], id);
            let name = before.name_of(id.id()).unwrap().unwrap();
            assert_eq!(after.name_of(id.id()).unwrap(), Some(name));
        }
    }
    for &arrival in &current[if mutual { 2 } else { 1 }..] {
        assert!(!old.contains(&arrival));
        assert_eq!(after.name_of(arrival.id()).unwrap(), None);
    }
    (sibling_first, Ok(()))
}

fn check_both_orders(mutual: bool) {
    // Slot allocation is permuted. Check the actual materialization order.
    let mut cases = [[1, 3], [3, 1]].map(|allocation| rename_and_refill(mutual, allocation));
    cases.sort_by_key(|&(sibling_first, _)| sibling_first);
    assert!(
        matches!(cases, [(false, Ok(())), (true, Ok(()))]),
        "{cases:?}"
    );
}

#[test]
fn a_sibling_cannot_take_the_keeper_of_a_renamed_entry() {
    check_both_orders(false);
}

#[test]
fn two_keepers_can_refill_each_others_vacated_keys() {
    check_both_orders(true);
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace="ledger.side", role=Role)]
pub struct Side {
    key: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    MoveBirth,
    RenewBirth,
    SameKey,
    OmitBirth,
    Absorb,
    Merge,
    Split,
    Transfer,
}

fn consume_and_refill(change: Change, order: [u64; 3]) -> Result<(), Error> {
    // A consumes a prior, B refills its address, C supplies the cross-writer
    // prior. On a second edit C takes B's row while A repeats the same plan.
    let refilled = match change {
        Change::Absorb | Change::Merge => 3,
        Change::Split
        | Change::Transfer
        | Change::MoveBirth
        | Change::RenewBirth
        | Change::SameKey
        | Change::OmitBirth => 1,
    };
    let result = if matches!(change, Change::Absorb | Change::SameKey | Change::OmitBirth) {
        1
    } else {
        2
    };
    let (home, _) = Home::<NamedLedger>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<PostInvoice, Invoice>(move |reads, invoice, rows| {
            let writer = reads.field(invoice, Invoice::NUMBER)?;
            let step = reads.field(invoice, Invoice::CENTS)?;
            let mut emit = |key, plan| {
                let payment = rows.target::<Settlement>(Number(7))?.into();
                let entry = rows.put(
                    Number(key),
                    NewEntry {
                        cents: key,
                        payment,
                    },
                )?;
                if let Some(plan) = plan {
                    rows.name(entry, plan)
                } else {
                    Ok(())
                }
            };
            let birth = |n| {
                Some(if change == Change::RenewBirth {
                    NamePlan::renewable_birth::<Names>(&Number(n))
                } else {
                    NamePlan::birth::<Names>(&Number(n))
                })
            };
            match (writer, step) {
                (1, 0) if change != Change::Transfer => {
                    emit(1, birth(1))?;
                    if refilled == 3 {
                        emit(3, birth(3))?;
                    }
                }
                (3, 0) if change == Change::Transfer => emit(1, birth(1))?,
                (2, 0) => emit(5, None)?,
                (2, 1) if matches!(change, Change::SameKey | Change::OmitBirth) => {
                    emit(1, birth(1))?
                }
                (3, 2) if change == Change::SameKey => emit(1, birth(1))?,
                (2, 1) | (3, 2) => emit(refilled, None)?,
                (1, 1 | 2) => match change {
                    Change::Absorb => {
                        emit(1, Some(NamePlan::merge_keeping(Number(1), &[Number(3)])))?
                    }
                    Change::Merge => emit(2, Some(NamePlan::merge(&[Number(1), Number(3)])))?,
                    Change::Split => {
                        for key in [2, 4] {
                            emit(
                                key,
                                Some(NamePlan::split::<Names, _>(
                                    Number(1),
                                    Role::Entry,
                                    Side { key },
                                )),
                            )?;
                        }
                    }
                    Change::SameKey | Change::OmitBirth => {}
                    Change::MoveBirth | Change::RenewBirth => emit(2, birth(1))?,
                    Change::Transfer => emit(2, Some(NamePlan::merge_keeping(Number(1), &[])))?,
                },
                _ => {}
            }
            Ok(step)
        })
        .produce_rows::<PostPayment, Payment>(|reads, payment, rows| {
            let key = reads.field(payment, Payment::NUMBER)?;
            let entry = rows.target::<Entry>(Number(key))?.into();
            rows.put(Number(7), NewSettlement { entry })?;
            Ok(key)
        })
        .open()
        .unwrap();
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who)?;
    let ((writers, payment), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            let mut writers = Vec::new();
            for number in order {
                writers.push(d.insert(Invoice {
                    book,
                    number,
                    cents: 0,
                })?);
            }
            let payment = d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            Ok((writers, payment))
        })
        .and_then(Acted::executed)?;
    let entries = || {
        let view = s.pin().unwrap();
        view.query(Entries)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                let id = row.id().unwrap();
                (view.row(id).unwrap().cents, id)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let opening = entries();
    let name = s.pin()?.name_of(opening[&1].id())?.unwrap();
    let advance = |step| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            for &writer in &writers {
                d.set(writer, Invoice::CENTS, step)?;
            }
            d.set(payment, Payment::NUMBER, result)
        })
        .and_then(Acted::executed)
    };
    advance(1)?;
    let current = entries();
    let arrival = current[&refilled];
    let after = s.pin()?;
    if !matches!(change, Change::SameKey | Change::OmitBirth) {
        assert!(!opening.values().any(|&id| id == arrival));
        assert_eq!(after.name_of(arrival.id())?, None);
    }
    assert_eq!(
        after.row(after.row(arrival)?.payment)?.entry,
        current[&result]
    );
    let kept = after.name_of(current[&result].id())?.unwrap();
    match change {
        Change::Absorb => {
            assert_eq!(opening[&1], current[&1]);
            assert_eq!(name, kept);
        }
        Change::SameKey | Change::OmitBirth => {
            assert_eq!(name, kept);
            assert_eq!(opening[&1], arrival);
        }
        Change::MoveBirth => {
            assert_eq!(name, kept);
            assert_ne!(opening[&1], current[&2]);
        }
        Change::RenewBirth => {
            assert_eq!(name, kept);
            assert_eq!(opening[&1], current[&2]);
        }
        Change::Transfer => assert_eq!(name, kept),
        Change::Merge => assert_ne!(name, kept),
        Change::Split => {
            assert_ne!(name, kept);
            assert_ne!(after.name_of(current[&4].id())?.unwrap(), kept);
        }
    }
    if change == Change::OmitBirth {
        // The unchanged settlement still pins the named entry. A sibling
        // that only repeats its address cannot redirect that reference.
        assert!(matches!(
            advance(2),
            Err(Error::BrokenReference(b)) if b.breach == ReferenceBreach::Withdrawn
                && b.subject == payment.id() && b.field == "entry" && b.row == "ledger.settlement"
        ));
        assert_eq!(s.pin()?.commit(), after.commit());
        assert_eq!(entries(), current);
        return Ok(());
    }
    advance(2)?;
    assert_eq!(
        entries(),
        current,
        "a settled plan must allow ordinary handoff"
    );
    Ok(())
}

fn check_refills(change: Change) {
    let cases = [
        [1, 2, 3],
        [3, 2, 1],
        [2, 1, 3],
        [3, 1, 2],
        [1, 3, 2],
        [2, 3, 1],
    ]
    .map(|order| (order, consume_and_refill(change, order)));
    assert!(cases.iter().all(|(_, r)| r.is_ok()), "{cases:?}");
}

#[test]
fn a_sibling_can_refill_an_absorbed_key() {
    check_refills(Change::Absorb);
}

#[test]
fn a_sibling_can_refill_a_merge_parent() {
    check_refills(Change::Merge);
}

#[test]
fn a_sibling_can_refill_a_split_parent() {
    check_refills(Change::Split);
}

#[test]
fn a_sibling_can_refill_a_keeper_supplied_by_another_writer() {
    check_refills(Change::Transfer);
}

#[test]
fn a_sibling_can_refill_the_old_key_of_a_moved_birth() {
    check_refills(Change::MoveBirth);
}

#[test]
fn a_sibling_can_refill_the_old_key_of_a_moved_renewable_birth() {
    check_refills(Change::RenewBirth);
}

#[test]
fn a_sibling_repeating_the_same_birth_at_the_same_key_keeps_the_holder() {
    check_refills(Change::SameKey);
}

#[test]
fn an_unnamed_sibling_cannot_redirect_a_posted_reference() {
    check_refills(Change::OmitBirth);
}

#[test]
fn a_branch_dispute_cannot_silently_detach_a_posted_invoice() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let ((book, invoice, payment), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { year: 2026 })?;
            Ok((
                book,
                d.insert(Invoice {
                    book,
                    number: 2,
                    cents: 54,
                })?,
                d.insert(Payment {
                    book,
                    number: 2,
                    active: true,
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let dispute = branches.create("dispute").unwrap();
    branches.switch(dispute).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.delete(invoice)?;
        d.set(payment, Payment::ACTIVE, false)
    })
    .unwrap();
    branches.switch(worth_query_host::MAIN).unwrap();
    let (posted, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Payment {
                book,
                number: 1,
                active: true,
            })?;
            d.insert(Invoice {
                book,
                number: 1,
                cents: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();
    for result in [
        branches.review(dispute).map(drop),
        branches.merge_branch(dispute, None, None).map(drop),
    ] {
        assert!(
            matches!(&result,Err(Error::BrokenReference(b)) if b.breach==ReferenceBreach::Withdrawn && b.subject==posted.id() && b.field=="verification.posted"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

#[test]
fn cyclic_settlement_survives_history_moves_and_cold_replay() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(Book { year: 2026 }))
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let draft = branches.create("post").unwrap();
    let pick = branches.create("pick").unwrap();
    branches.switch(draft).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Invoice {
            book,
            number: 7,
            cents: 54,
        })?;
        d.insert(Payment {
            book,
            number: 7,
            active: true,
        })
    })
    .unwrap();
    let pin = s.pin().unwrap();
    let entry = pin.query(Entries).unwrap().rows()[0].id().unwrap();
    let payment = pin.row(entry).unwrap().payment;
    let commit = pin.commit();
    drop(pin);
    let check = |s: &worth_query_host::Session<Ledger>| {
        let p = s.pin().unwrap();
        assert_eq!(p.row(entry).unwrap().payment, payment);
        assert_eq!(p.row(payment).unwrap().entry, entry);
        assert!(p.edge::<Settles>(payment, entry).unwrap());
        assert!(p.edge::<SettledBy>(entry, payment).unwrap());
        assert!(p.edge::<Posted>(entry, payment).unwrap());
    };
    branches.switch(pick).unwrap();
    branches.cherry_pick(commit).unwrap();
    check(&s);
    let landed = s.pin().unwrap().commit();
    branches.revert_commit(landed).unwrap();
    assert!(s.pin().unwrap().query(Entries).unwrap().rows().is_empty());
    branches.switch(worth_query_host::MAIN).unwrap();
    assert!(branches.review(draft).unwrap().fast_forward());
    branches.merge_branch(draft, None, None).unwrap();
    check(&s);
    s.history().undo(&s.expected_head().unwrap()).unwrap();
    assert!(s.pin().unwrap().query(Entries).unwrap().rows().is_empty());
    s.history().redo(&s.expected_head().unwrap()).unwrap();
    check(&s);
    drop((s, home));
    let home = open(&disk);
    check(&home.session(who).unwrap());
}
