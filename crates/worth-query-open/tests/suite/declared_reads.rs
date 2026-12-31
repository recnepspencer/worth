//! Each attempt is made in its own commit. The fake set has valid tuple
//! positions and an empty manifest. A caught miss must remain fatal.
use super::{
    compile_fences::declared::*,
    fixture::{config, principal, OWNER},
    lean_vectors::{definition, numbers},
    Unlisted,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use worth_query_decl::lowering::WorthProducer;
use worth_query_decl::FormulaField;
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthProducer};
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_relational::ProducerDefect;

type Missing = Unlisted<Claims>;

#[derive(WorthProducer)]
#[worth(name="tasks.audit",subject=Task,output=u64,includes(Missing,Position),reads(Task::BOARD))]
pub struct Audit;

worth_program! {
    pub struct Journal;
    name:"tasks.journal",

    declare: [Board,Task, Audit, Edit, Next],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_lying_marker_is_refused_and_latched() {
    let lean = include_str!(
        "../../../../proofs/lean/composition/ordered_settlement/OrderedSettlement.lean"
    );
    let mut results = Vec::new();
    for kind in 0..18 {
        let called = Arc::new(AtomicBool::default());
        let entered = called.clone();
        let disk = RamDisk::new();
        let (home, _) =
            worth_query_open::HomeBuilder::<Journal>::new(RamMedia::new(&disk), config())
                .bind_producer::<Audit>(move |r, id| {
                    let board = r.read_field(id, Task::BOARD)?;
                    let probe = worth_query_decl::lowering::OrderedProbe::succ(0);
                    let mut check = r.scoped::<Missing>();
                    let refused = match kind {
                        0 => check.read_field(id, Task::COST).is_err(),
                        1 => check.formula_value(id, Task::RULE).is_err(),
                        2 => check.outgoing::<Next>(id).is_err(),
                        3 | 16 => check.incoming::<Next>(id).is_err(),
                        4 => check.output::<Cost>(id).is_err(),
                        5 | 15 => check.probe::<ByCost>(board, probe).is_err(),
                        6 => check.name_of::<Names>(id.id()).is_err(),
                        7 => check.linked_field::<Next, _, _>(id, Task::COST).is_err(),
                        8 => check.earlier().read_field(id, Task::COST).is_err(),
                        9 => check.earlier().output::<Cost>(id).is_err(),
                        10 => check.earlier().probe::<ByCost>(board, probe).is_err(),
                        11 => check.departing::<Item>().is_err(),
                        12 => check.predecessor::<Next, ByCost>(id, probe).is_err(),
                        13 => check.dispute_precedence::<Next>(id, id).is_err(),
                        14 => check.reaches::<Chain>(id, id).is_err(),
                        17 => false,
                        _ => unreachable!(),
                    };
                    assert_eq!(refused, kind != 17, "kind {kind}");
                    let later = r.scoped::<Position>().read_field(id, Task::POSITION);
                    assert_eq!(later.is_err(), refused);
                    entered.store(true, Ordering::SeqCst);
                    Ok(later.unwrap_or_default())
                })
                .open()
                .unwrap();
        let who = principal(&home, "editor", OWNER);
        let session = home.session(who).unwrap();
        let head = session.pin().unwrap().commit();
        let result = session
            .act(Run::fresh(who, Edit {}), |d, _| {
                let board = d.insert(Board { version: 1 })?;
                d.insert(Task {
                    board,
                    position: 7,
                    cost: 2,
                    rule: FormulaField::new("=cost + 1"),
                })
            })
            .and_then(Acted::executed);
        assert!(called.load(Ordering::SeqCst), "kind {kind}: {result:?}");
        let pin = session.pin().unwrap();
        assert_eq!(head == pin.commit(), result.is_err());
        match result {
            Ok((id, _)) => {
                assert_eq!(pin.output::<Audit>(id).unwrap(), Some(7));
                results.push(1);
            }
            // A linked read crosses classes, so its refusal names nothing.
            Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE" && kind == 7 => results.push(0),
            Err(error) => {
                let undeclared = matches!(
                    worth_query_runtime::error_inner(&error),
                    worth_query_runtime::ErrorInner::ProducerDefect {
                        producer,
                        defect: ProducerDefect::Undeclared,
                        ..
                    } if *producer == Audit::PRODUCER.name()
                );
                assert!(undeclared && kind != 7, "kind {kind}: {error:?}");
                results.push(0);
            }
        }
    }
    assert_eq!(results, numbers(definition(lean, "declaredReadsVector")));
}
