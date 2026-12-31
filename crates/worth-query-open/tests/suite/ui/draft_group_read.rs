use worth_query_decl::lowering::WorthAction;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthIndex,
};
use worth_query_host::{Draft, Error};

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    pub credit_limit: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.customer")]
pub struct Customer {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.allocation", disclosed_with = Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub amount: i64,
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.by_pocket.group",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.by_pocket", group=Pockets,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPocket;

#[derive(WorthIndex)]
#[worth(name = "bank.credit", on = Account, ordered(credit_limit))]
pub struct ByCreditLimit;

pub struct Inspect;
impl worth_query_decl::__macro::WorthDeclaration for Inspect {
    type Kind = worth_query_decl::lowering::Action;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Action(<Self as WorthAction>::ACTION);
}
impl WorthAction for Inspect {
    type Basis = worth_query_decl::lowering::Latest;
    type Subject = worth_query_decl::EntityId;
    const ACTION: worth_query_decl::lowering::ActionDecl =
        worth_query_decl::lowering::ActionDecl::new("bank.inspect", 1);
    fn subject(&self, actor: worth_query_decl::EntityId) -> Self::Subject {
        actor
    }
}
impl worth_query_decl::lowering::Reads<Allocation> for Inspect {}

worth_program! {
    pub struct Bank;
    name: "bank",



    declare: [ByCreditLimit, Account, Customer, Allocation, Inspect, ByPocket],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn inspect(
    draft: &mut Draft<'_, Bank, Inspect>,
    owner: EntityRef<Account>,
) -> Result<worth_query_ops::SignedTotal, Error> {
    use worth_query_ops::OpsDraftAdvancedExt;
    draft.staged_total::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
        owner,
        (7,),
    ))
}

fn main() {}
