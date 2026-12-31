//! A gate that hides its own refused charge admits nothing and refuses
//! nothing: the preview ends with the stop, and the target stays put.

use worth_query_decl::lowering::{BranchGateDecl, BranchPolicyDecl, WorthBranchPolicy, WorthGate};
use worth_query_decl::{
    worth_program, BranchAuthorization, Landing, RebacPolicy, Scope, ScopeKey, ScopeRows,
    Violation, WorthAction, WorthBranch, WorthEntity,
};
use worth_query_host::{Acted, Error, Run, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::GateReadiness;
use worth_query_ops::OpsReadinessExt;

use crate::suite::fixture::{budget, config, principal, OWNER};

#[derive(WorthEntity)]
#[worth(name = "press.sheet")]
pub struct Sheet {
    /// What the gate charges before it decides.
    pub units: u64,
    pub sound: bool,
}

#[derive(WorthAction)]
#[worth(name = "press.edit", writes(Sheet))]
pub struct Edit {}

struct Sound;
impl WorthGate for Sound {
    const NAME: &'static str = "press.sound";
    const REASONS: &'static [&'static str] = &["unsound"];
    type Entity = Sheet;

    fn prepare_scope(_: &Landing) -> Scope<Sheet> {
        Scope::partition(ScopeKey::DEFAULT)
    }

    fn check(_: &Landing, _: &Scope<Sheet>, rows: ScopeRows<'_, Sheet>) -> Result<(), Violation> {
        for row in rows.iter() {
            drop(rows.charge(row.get(Sheet::UNITS)?));
            if !row.get(Sheet::SOUND)? {
                return Err(Violation::with_subject("unsound", row.id()));
            }
        }
        Ok(())
    }
}

pub struct Guarded;
impl ::worth_query_decl::__macro::WorthDeclaration for Guarded {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Guarded {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("press.guarded", &[BranchGateDecl::of::<Sound>()], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Guarded)]
pub struct Main;

#[worth_query_host::action(name = "press.insert_sheet", writes(Sheet))]
pub fn insert_sheet(
    d: &mut worth_query_host::Draft<'_, Press, InsertSheet>,
    scope: Option<u64>,
    units: u64,
    sound: bool,
) -> Result<worth_query_decl::EntityRef<Sheet>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Sheet { units, sound }),
        None => d.insert(Sheet { units, sound }),
    }
}

worth_program! {
    pub struct Press;
    name: "press",


    declare: [Guarded, Main, Sheet, Edit, InsertSheet],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Far more than a preview of one sheet spends otherwise.
const CEILING: u64 = 1 << 20;
const EXCESS: u64 = 1 << 40;

/// The gate's word on landing one sheet on `MAIN`, whose gate charges
/// `units` and then finds the sheet `sound` or not.
fn previewed(units: u64, sound: bool) -> Result<GateReadiness, Error> {
    let config = config().execution(worth_query_open::ExecutionProfile {
        merge_reviews: budget(CEILING, 1 << 30),
        ..Default::default()
    });
    let (home, _) =
        worth_query_open::HomeBuilder::<Press>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let session = home.session(principal(&home, "printer", OWNER)).unwrap();
    let head = |session: &Session<Press>| session.pin().unwrap().commit();
    let before = head(&session);
    let draft = session.branches().create("draft").unwrap();
    session.branches().switch(draft).unwrap();
    session
        .act(Run::fresh(InsertSheet {
            scope: None,
            units,
            sound,
        }))
        .and_then(Acted::executed)
        .unwrap();
    session.branches().switch(MAIN).unwrap();
    let review = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(draft));
    assert_eq!(head(&session), before);
    review.map(|review| review.readiness().unwrap().details().gates[0].1)
}

#[test]
fn a_gate_that_hides_its_overcharge_ends_the_preview_with_the_stop() {
    for sound in [true, false] {
        let refused = previewed(EXCESS, sound).unwrap_err();
        assert_eq!(
            refused.interruption(),
            Some(worth_query_host::Interruption::BudgetExceeded)
        );
        assert_eq!(refused.gate(), None, "a stop is not the gate's refusal");
    }
}

#[test]
fn a_charge_within_the_budget_leaves_the_gates_answer_standing() {
    for units in [0, 16] {
        assert_eq!(previewed(units, true).unwrap(), GateReadiness::Pass);
        assert_eq!(previewed(units, false).unwrap(), GateReadiness::Fail);
    }
}
