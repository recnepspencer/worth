use worth_query_decl::{Scope, ScopeRows, Violation, WorthEntity};
use worth_query_decl::lowering::{ChangedKey, WorthInvariant, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.account")]
pub struct Account {
    pub region: u32,
}

#[derive(WorthEntity)]
#[worth(name = "acme.branch_office")]
pub struct Office {
    pub region: u32,
}

pub struct SameRegion;

impl ::worth_query_decl::__macro::WorthDeclaration for SameRegion { type Kind = ::worth_query_decl::lowering::Rule; type Binding = ::worth_query_decl::__macro::ManualBound; const ENTRY: ::worth_query_decl::__macro::ProgramEntry = ::worth_query_decl::__macro::ProgramEntry::Rule(::worth_query_decl::lowering::RuleDecl::of::<Self>()); }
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
