use worth_query_decl::*;
#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::WorthNameRole)]
#[worth(name = "plan.roles")]
pub enum Role { Main = 1 }
#[derive(worth_query_decl::WorthNamingScheme)]
#[worth(name = "plan.names", entity = Drawing, role = Role)]
pub struct Names;
#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "plan.references")]
pub struct ReferencesGate;
pub struct Release;
impl worth_query_decl::WorthBranchPolicy for Release {
    const POLICY: worth_query_decl::BranchPolicyDecl = worth_query_decl::BranchPolicyDecl::new(
        "plan.release", &[worth_query_decl::BranchGateDecl::reference::<ReferencesGate>()], &[]);
}

#[derive(WorthEntity)]
#[worth(name = "plan.drawing")]
pub struct Drawing { pub number: u64 }
#[derive(WorthEntity)]
#[worth(name = "plan.datum", disclosed_with = Drawing)]
pub struct Datum {
    pub drawing: EntityRef<Drawing>,
    pub state: Option<NameStanding>,
    #[worth(on_broken = clear, standing = state)]
    pub target: Option<NamedRef<Names>>,
}
fn main() {
    let parts = worth_query_decl::lowering::ProgramParts::new().entities(&[Drawing::ENTITY, Datum::ENTITY]).naming(&[Names::SCHEME]);
    ProgramDecl::assemble("plan", 1, &parts).unwrap();
}
