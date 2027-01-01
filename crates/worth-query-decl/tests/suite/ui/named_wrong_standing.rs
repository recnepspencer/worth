use worth_query_decl::{NamedRef, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::advanced_naming::WorthNameRole)]
#[worth(name = "plan.roles")]
pub enum Role { Main = 1 }
#[derive(worth_query_decl::advanced_naming::WorthNamingScheme)]
#[worth(name = "plan.names", entity = Datum, role = Role)]
pub struct Names;


#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask, standing = state)]
    target: NamedRef<Names>,
    state: u64,
}

fn main() {}
