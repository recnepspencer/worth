use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "shop.item")]
pub struct Item {
    pub price: i64,
}

#[gate(name = "shop.priced", on = Item, bypassable_by = Ability::Write)]
pub fn priced(_: &Landing, _: ScopeRows<'_, Item>) -> Result<(), Violation> {
    Ok(())
}

fn main() {}
