use worth_query_decl::{NamedRef, WorthSchema};
#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::WorthNameRole)]
#[worth(namespace = "plan.roles")]
pub enum Role { Main = 1 }
#[derive(worth_query_decl::WorthNamingScheme)]
#[worth(scheme = "plan.names", entity = Datum, role = Role)]
pub struct Names;


#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask, standing = state)]
    target: NamedRef<Names>,
    state: u64,
}

fn main() {}
