use worth_query_decl::{Scope, ScopeRows, Violation, WorthEntity};
use worth_query_decl::lowering::{ChangedKey, WorthInvariant, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.account")]
pub struct Account {
    pub region: u32,
}

pub struct RegionCap;

impl ::worth_query_decl::__macro::WorthDeclaration for RegionCap { type Kind = ::worth_query_decl::lowering::Rule; type Binding = ::worth_query_decl::__macro::ManualBound; const ENTRY: ::worth_query_decl::__macro::ProgramEntry = ::worth_query_decl::__macro::ProgramEntry::Rule(::worth_query_decl::lowering::RuleDecl::of::<Self>()); }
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
