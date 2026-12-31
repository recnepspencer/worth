//! A clerk can see credit remaining after a hold without learning the PIN.
use super::program::{account, Account, ClearingHub, Customer, CLERK, TELLER};
use crate::suite::fixture::{config, principal, text};
use crate::suite::lean_vectors::{definition, numbers};
use worth_query_decl::lowering::{Disclosed, FieldPolicy, Read, WorthProducer};
use worth_query_decl::{
    lowering::ProducerDecl, lowering::ProgramScope, worth_program, BranchAuthorization,
    ProgramDecl, RebacPolicy, WorthProducer, WorthReads,
};
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[worth_query_host::action(name = "bank.hold", writes(Account, Customer, ClearingHub))]
pub fn hold(
    w: &mut worth_query_host::Draft<'_, Holds, Hold>,
    target: Option<worth_query_decl::EntityRef<Account>>,
    delta: i64,
) -> Result<worth_query_decl::EntityRef<Account>, worth_query_host::Error> {
    if let Some(id) = target {
        w.add(id, Account::BALANCE, delta)?;
        Ok(id)
    } else {
        let owner = w.insert(Customer { name: text("Ada") })?;
        let hub = w.insert(ClearingHub { code: text("CHX") })?;
        w.insert(account(owner, hub, "cash"))
    }
}

#[derive(WorthReads)]
#[worth(reads(Account::{AVAILABLE_CREDIT}))]
pub struct Credit;

#[derive(WorthProducer)]
#[worth(name = "bank.remaining", subject = Account, output = i64, includes(Credit))]
pub struct Remaining;

worth_program! {
    pub struct Holds;
    name: "bank.holds",



    declare: [Customer, ClearingHub, Account, Remaining, Hold],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_hold_settles_available_credit_beside_a_sealed_pin() {
    let home =
        worth_query_open::HomeBuilder::<Holds>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Remaining>(|reads, id| {
                Ok(reads
                    .scoped::<Credit>()
                    .read_field(id, Account::AVAILABLE_CREDIT)?)
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "teller", TELLER);
    let teller = home.session(who).unwrap();
    let clerk = home.session(principal(&home, "clerk", CLERK)).unwrap();
    let (id, _) = teller
        .act(Run::fresh(Hold {
            target: None,
            delta: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let before = clerk.pin().unwrap();
    assert_eq!(before.view(id).unwrap().tax_id, Disclosed::Withheld);
    assert_eq!(before.output::<Remaining>(id).unwrap(), Some(400));
    teller
        .act(Run::fresh(Hold {
            target: Some(id),
            delta: 50,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        clerk.pin().unwrap().output::<Remaining>(id).unwrap(),
        Some(350)
    );
}

#[derive(WorthReads)]
#[worth(reads(Account::TAX_ID))]
struct Tax;

#[derive(WorthProducer)]
#[worth(name="bank.reporting", subject=Account, reads(Account::AVAILABLE_CREDIT), includes(Tax), output = u64)]
struct Reporting;

#[test]
fn release_vector_distinguishes_selected_siblings_sets_and_row_existence() {
    use super::loan_schedule::{Instalment, Loan, Next};
    use worth_query_decl::lowering::{WorthEntity, WorthRelation};
    const SECRET: Read = Read::Field(Account::PIN.id());
    const DIRECT: ProducerDecl = Remaining::PRODUCER.reads(&[SECRET]);
    const INCLUDED: ProducerDecl = Remaining::PRODUCER.reads(&[Read::Includes(&[SECRET])]);
    const WRITER: ProducerDecl = Reporting::PRODUCER.emits::<Instalment>();
    const ENTITIES: &[worth_query_decl::lowering::EntityDecl] = &[
        Account::ENTITY,
        Customer::ENTITY,
        ClearingHub::ENTITY,
        Loan::ENTITY,
        Instalment::ENTITY,
    ];
    let parts = worth_query_decl::lowering::ProgramParts {
        entities: ENTITIES,
        relations: &[Next::RELATION],
        ..Holds::OWN
    };
    let policy = |declarations: &'static [ProducerDecl]| {
        let name = declarations[0].name();
        match ProgramDecl::assemble(
            "bank.holds",
            1,
            &worth_query_decl::lowering::ProgramParts {
                producers: declarations,
                ..parts
            },
        ) {
            Ok(p) => match p.produced_policy(name).unwrap() {
                FieldPolicy::Open => 0,
                FieldPolicy::Sensitive => 1,
                other @ (FieldPolicy::Capability(_) | FieldPolicy::Secret) => {
                    panic!("unexpected policy {other:?}")
                }
            },
            Err(e) => {
                let reason = if name == Remaining::PRODUCER.name() {
                    "a secret field"
                } else {
                    "requires open inputs"
                };
                assert!(e.to_string().contains(reason), "{e}");
                3
            }
        }
    };
    let actual = [
        policy(&[Remaining::PRODUCER]),
        policy(&[Reporting::PRODUCER]),
        policy(&[DIRECT]),
        policy(&[INCLUDED]),
        policy(&[WRITER]),
    ];
    let lean = include_str!(
        "../../../../../proofs/lean/composition/ordered_settlement/OrderedSettlement.lean"
    );
    assert_eq!(numbers(definition(lean, "releaseVector")), actual);
}
