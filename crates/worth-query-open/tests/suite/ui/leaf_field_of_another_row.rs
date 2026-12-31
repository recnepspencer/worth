mod draft_group_read;
use draft_group_read::{Pockets, Account};
use worth_query_decl::{EntityRef, WorthEntity, WorthReduction, ExactSum};
use worth_query_decl::lowering::{WorthEntity, WorthReduction};

#[derive(WorthEntity)]
#[worth(name="bank.transfer", disclosed_with=Account)]
pub struct Transfer {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub amount: i64,
}

// Even a field of exactly the same type and position belongs to its own row.
#[derive(WorthReduction)]
#[worth(name="bank.foreign",group=Pockets,leaf(Transfer::AMOUNT),summary=ExactSum<i64>)]
struct Foreign;
fn main() {}
