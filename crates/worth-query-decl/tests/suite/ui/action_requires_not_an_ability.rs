use worth_query_decl::{BoundedString, WorthAction, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "fence.purchase_order")]
pub struct PurchaseOrder {
    pub title: BoundedString<8>,
}

// An action requires one ability on its subject: a built-in word or a
// `#[derive(WorthAbilities)]` variant, never a free-standing name.
#[derive(WorthAction)]
#[worth(action = "fence.approve", writes(PurchaseOrder), requires = ApprovePo)]
pub struct Approve {}

fn main() {}
