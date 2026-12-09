use worth_query_decl::{ChangedKey, Scope, ScopeRows, Violation, WorthInvariant, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.account")]
pub struct Account {
    pub region: u32,
}

pub struct RegionCap;

impl WorthInvariant for RegionCap {
    const NAME: &'static str = "acme.region_cap";
    type Entity = Account;

    fn prepare_scope(changed: ChangedKey<'_, Account>) -> Scope<Account> {
        let _region = changed.get(Account::REGION);
        Scope::partition(changed.scope_key())
    }

    fn check(_: &Scope<Account>, _: ScopeRows<'_, Account>) -> Result<(), Violation> {
        Ok(())
    }
}

fn main() {}
