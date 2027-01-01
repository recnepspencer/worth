use worth_query_decl::*;
use worth_query_decl::lowering::*;
#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::advanced_naming::WorthNameRole)]
#[worth(name = "plan.roles")]
pub enum Role { Main = 1 }
#[derive(worth_query_decl::advanced_naming::WorthNamingScheme)]
#[worth(name = "plan.names", entity = Drawing, role = Role)]
pub struct Names;
#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "plan.references")]
pub struct ReferencesGate;
pub struct Release;
impl ::worth_query_decl::__macro::WorthDeclaration for Release { type Kind = ::worth_query_decl::lowering::Policy; type Binding = ::worth_query_decl::__macro::ManualBound; const ENTRY: ::worth_query_decl::__macro::ProgramEntry = ::worth_query_decl::__macro::ProgramEntry::Policy(<Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY); }
impl worth_query_decl::lowering::WorthBranchPolicy for Release {
    const POLICY: worth_query_decl::lowering::BranchPolicyDecl = worth_query_decl::lowering::BranchPolicyDecl::new(
        "plan.release", &[worth_query_decl::lowering::BranchGateDecl::reference::<ReferencesGate>()], &[]);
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
