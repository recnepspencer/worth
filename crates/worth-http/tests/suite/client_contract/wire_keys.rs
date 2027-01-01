// A hand-declared field need not be a Rust identifier.
use super::{Customer, Page, Test};
use worth_http::{ClientTarget, WorthHttpRouter};
use worth_query_decl::lowering::*;
use worth_query_decl::lowering::{DisclosedField, FieldDecl, Openness, RowSlots};
use worth_query_decl::*;

const KEY: &str = "x\"\\\n]; raise Exception() #";
struct Label(bool);
impl worth_query_decl::__macro::WorthDeclaration for Label {
    type Kind = worth_query_decl::lowering::Entity;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Entity(<Self as WorthEntity>::ENTITY);
}
impl WorthRow for Label {
    type Kind = ();
    const ROW_NAME: &'static str = Customer::ROW_NAME;
    const VERSION: u16 = Customer::VERSION;
    const FIELDS: &'static [FieldDecl] = &[FieldDecl::of::<bool>(KEY)];
    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(vec![self.0.write_slot()?])
    }
    fn from_slots(slots: &[Option<Value>]) -> Result<Self, Error> {
        Ok(Self(RowSlots::admit::<Self>(slots)?.field(0)?))
    }
}
impl WorthEntity for Label {
    type Profile = worth_query_decl::lowering::Ordinary;
    type Origin = worth_query_decl::lowering::Authored;
    type Key = worth_query_decl::lowering::NoKey;
    const ENTITY: EntityDecl = Customer::ENTITY.fields(Self::FIELDS);
    type View = bool;
    type Openness = Openness<true>;
    fn view(slots: &[Option<DisclosedField>]) -> Result<bool, Error> {
        bool::read_slot(
            slots
                .first()
                .and_then(Option::as_ref)
                .and_then(DisclosedField::value),
            KEY,
        )
    }
}

#[worth_query_decl::listing(name="bank.labels",from=Label,public,limit=10)]
#[derive(Default)]
struct Labels;

worth_program! {
    struct Directory;
    name:"directory",

    declare: [Label, Labels],
    authorization:BranchAuthorization::all_from(RebacPolicy::new())
}

#[test]
fn hostile_wire_keys_remain_data_in_every_target() -> Test {
    let mut routes = WorthHttpRouter::<Directory>::new();
    routes.query::<Labels, Page>("/labels")?;
    let contract = routes.client_contract()?;
    let literal = serde_json::to_string(KEY)?;
    for target in [
        ClientTarget::TypeScript,
        ClientTarget::Python,
        ClientTarget::OpenApi,
    ] {
        let plan = contract.plan(target)?;
        assert!(plan.files().values().any(|body| body.contains(&literal)));
        assert!(plan.files().values().all(|body| !body.contains(KEY)));
    }
    Ok(())
}
