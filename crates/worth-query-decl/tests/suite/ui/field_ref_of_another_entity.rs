use worth_query_decl::{ChangedKey, Scope, ScopeRows, Violation, WorthInvariant, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.account")]
pub struct Account {
    pub region: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.branch_office")]
pub struct Office {
    pub region: u32,
}

pub struct SameRegion;

impl WorthInvariant for SameRegion {
    const NAME: &'static str = "acme.same_region";
    type Entity = Account;

    fn prepare_scope(changed: ChangedKey<'_, Account>) -> Scope<Account> {
        Scope::partition(changed.scope_key())
    }

    fn check(_: &Scope<Account>, rows: ScopeRows<'_, Account>) -> Result<(), Violation> {
        for row in rows.iter() {
            row.get(Office::REGION)?;
        }
        Ok(())
    }
}

fn main() {}
