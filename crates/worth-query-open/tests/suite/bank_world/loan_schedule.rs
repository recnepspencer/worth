//! A repayment schedule's next instalment may be emitted later, even in a cycle.
use crate::suite::fixture::{config, principal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthKey,
    WorthProducer, WorthQuery,
};
use worth_query_host::{Acted, ApprovalDigest, Home, Run, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "bank.loan", keyed = crate::suite::fixture::TextKey)]
pub struct Loan {
    pub months: u64,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "bank.payment", version = 1)]
pub struct InstalmentKey {
    loan: EntityRef<Loan>,
    month: u64,
}

#[derive(WorthEntity)]
#[worth(name="bank.instalment",emitted_key=InstalmentKey,disclosed_with=Loan,via=loan)]
pub struct Instalment {
    pub loan: EntityRef<Loan>,
    pub month: u64,
    #[worth(link=Next)]
    pub next: EntityRef<Instalment>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="bank.next",from=Instalment,to=Instalment,max_out=1,on_delete=block)]
pub struct Next;
#[derive(WorthProducer)]
#[worth(name="bank.schedule", subject = Loan, output=u64, emits(Instalment), reads(Loan::MONTHS))]
pub struct Schedule;
#[worth_query_host::action(name = "bank.issue", writes(Loan))]
pub fn issue(
    d: &mut worth_query_host::Draft<'_, Lending, Issue>,
    key: worth_query_decl::BoundedString<32>,
    months: u64,
) -> Result<EntityRef<Loan>, worth_query_host::Error> {
    d.insert_keyed(
        &crate::suite::fixture::TextKey::new(key.as_str()),
        Loan { months },
    )
}
#[derive(WorthQuery)]
#[worth(name="bank.payments",from=Instalment,public,order_by(month), limit = 1000)]
pub struct Payments;
#[worth_query_host::action(name = "bank.lending.insert_loan", writes(Loan))]
pub fn insert_loan(
    d: &mut worth_query_host::Draft<'_, Lending, InsertLoan>,
    scope: Option<u64>,
    months: u64,
) -> Result<worth_query_decl::EntityRef<Loan>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Loan { months }),
        None => d.insert(Loan { months }),
    }
}

worth_program! {
    pub struct Lending;
    name:"bank.lending",



    declare: [Loan,Instalment, Schedule, Issue, Payments, Next, InsertLoan],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, shuffled: bool) -> Home<Lending> {
    worth_query_open::HomeBuilder::<Lending>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Schedule>(move |reads, loan, rows| {
            let months = reads.read_field(loan, Loan::MONTHS)?;
            let mut order: Vec<_> = (0..months).collect();
            if shuffled {
                order.sort_by_key(|m| m.reverse_bits());
            }
            for month in order {
                let next = rows.target::<Instalment>(InstalmentKey {
                    loan,
                    month: (month + 1) % months,
                })?;
                rows.put(
                    InstalmentKey { loan, month },
                    NewInstalment {
                        month,
                        next: next.into(),
                    },
                )?;
            }
            Ok(months)
        })
        .open()
        .unwrap()
        .0
}

fn ring(months: u64, shuffled: bool) -> (ApprovalDigest, Vec<EntityRef<Instalment>>) {
    let disk = RamDisk::new();
    let home = open(&disk, shuffled);
    let who = principal(&home, "lender", OWNER);
    let session = home.session(who).unwrap();
    let branches = session.branches();
    let fork = branches.create("schedule").unwrap();
    branches.switch(fork).unwrap();
    let (loan, _) = session
        .act(Run::fresh(InsertLoan {
            scope: None,
            months,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = session.pin().unwrap();
    let ids: Vec<_> = pin
        .query(Payments)
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.id().unwrap())
        .collect();
    assert_eq!(ids.len(), usize::try_from(months).unwrap());
    for (i, &id) in ids.iter().enumerate() {
        let next = ids[(i + 1) % ids.len()];
        let row = pin.get_row(id).unwrap().unwrap();
        assert_eq!((row.loan, row.month, row.next), (loan, i as u64, next));
        assert!(pin.edge::<Next>(id, next).unwrap());
        let reverse = pin.neighbors_in::<Next>(next, 2).unwrap();
        assert_eq!(reverse.steps().len(), 1);
        assert_eq!(reverse.steps()[0].1.id().unwrap(), id);
    }
    drop(pin);
    branches.switch(MAIN).unwrap();
    let digest = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap()
        .digest()
        .unwrap();
    (digest, ids)
}

#[test]
fn keyed_outputs_resolve_shuffled_rings() {
    for months in [1, 2, 3, 1000] {
        assert_eq!(ring(months, false), ring(months, true));
    }
}

#[test]
fn a_recyclable_loan_cannot_supply_the_life_of_a_target() {
    let home = open(&RamDisk::new(), false);
    let who = principal(&home, "lender", OWNER);
    let session = home.session(who).unwrap();
    let before = session.pin().unwrap().commit();
    let result = session
        .act(Run::fresh(Issue {
            key: worth_query_decl::BoundedString::new("loan").unwrap(),
            months: 1,
        }))
        .and_then(Acted::executed);
    assert!(result.is_err());
    assert_eq!(session.pin().unwrap().commit(), before);
}

#[test]
fn unresolved_forward_target_refuses_the_whole_batch() {
    let (home, _) =
        worth_query_open::HomeBuilder::<Lending>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Schedule>(|_, loan, rows| {
                let next = rows.target::<Instalment>(InstalmentKey { loan, month: 2 })?;
                rows.put(
                    InstalmentKey { loan, month: 1 },
                    NewInstalment {
                        month: 1,
                        next: next.into(),
                    },
                )?;
                Ok(1)
            })
            .open()
            .unwrap();
    let who = principal(&home, "lender", OWNER);
    let session = home.session(who).unwrap();
    let before = session.pin().unwrap().commit();
    let error = session
        .act(Run::fresh(InsertLoan {
            scope: None,
            months: 2,
        }))
        .and_then(Acted::executed)
        .err()
        .unwrap();
    let worth_query_runtime::ErrorInner::Relational(inner) =
        worth_query_runtime::error_inner(&error)
    else {
        panic!("{error:?}")
    };
    let worth_relational::Error::BrokenReference(b) = inner.as_ref() else {
        panic!("{error:?}")
    };
    assert_eq!(
        (b.row, b.field, b.breach),
        (
            "bank.instalment",
            "next",
            worth_query_ops::ReferenceBreach::Missing
        )
    );
    assert_eq!(session.pin().unwrap().commit(), before);
}

#[test]
fn put_and_target_reject_another_live_loans_key_even_if_caught() {
    for at_put in [false, true] {
        let origin = std::sync::Arc::new(std::sync::OnceLock::new());
        let remembered = origin.clone();
        let (home, _) =
            worth_query_open::HomeBuilder::<Lending>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_row_producer::<Schedule>(move |_, loan, rows| {
                    let key = InstalmentKey { loan, month: 0 };
                    let next = rows.target::<Instalment>(key)?;
                    if let Some(&other) = remembered.get() {
                        let foreign = InstalmentKey {
                            loan: other,
                            month: 0,
                        };
                        if at_put {
                            assert!(rows
                                .put(
                                    foreign,
                                    NewInstalment {
                                        month: 0,
                                        next: next.into()
                                    }
                                )
                                .is_err());
                        } else {
                            assert!(rows.target::<Instalment>(foreign).is_err());
                        }
                    } else {
                        rows.put(
                            key,
                            NewInstalment {
                                month: 0,
                                next: next.into(),
                            },
                        )?;
                    }
                    Ok(1)
                })
                .open()
                .unwrap();
        let who = principal(&home, "lender", OWNER);
        let session = home.session(who).unwrap();
        let issue = || {
            session
                .act(Run::fresh(InsertLoan {
                    scope: None,
                    months: 1,
                }))
                .and_then(Acted::executed)
        };
        let (first, _) = issue().unwrap();
        origin.set(first).unwrap();
        let before = session.pin().unwrap().commit();
        assert!(issue().is_err());
        assert_eq!(session.pin().unwrap().commit(), before);
    }
}
