// A hand-declared field need not be a Rust identifier.
use super::{Customer, Page, Test};
use worth_http::{ClientTarget, WorthHttpRouter};
use worth_query_decl::*;

const KEY: &str = "x\"\\\n]; raise Exception() #";
struct Label(bool, bool, bool, i32);
impl WorthRow for Label {
    const ROW_NAME: &'static str = Customer::ROW_NAME;
    const VERSION: u16 = Customer::VERSION;
    const FIELDS: &'static [FieldDecl] = &[
        FieldDecl::of::<bool>(KEY),
        FieldDecl::of::<bool>("mro"),
        FieldDecl::of::<bool>("__init__"),
        FieldDecl::of::<i32>("bool"),
    ];
    fn into_slots(self) -> Result<Vec<Option<Value>>, Error> {
        Ok(vec![
            self.0.write_slot()?,
            self.1.write_slot()?,
            self.2.write_slot()?,
            self.3.write_slot()?,
        ])
    }
    fn from_slots(slots: &[Option<Value>]) -> Result<Self, Error> {
        let row = RowSlots::admit::<Self>(slots)?;
        Ok(Self(
            row.field(0)?,
            row.field(1)?,
            row.field(2)?,
            row.field(3)?,
        ))
    }
}
impl WorthEntity for Label {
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

#[derive(Default, WorthQuery)]
#[worth(query="bank.labels",from=Label,public,limit=10)]
struct Labels;

worth_program! {
    struct Directory;
    name:"directory", entities:[Label], actions:[], queries:[Labels],
    authorization:BranchAuthorization::all_from(RebacPolicy::new())
}

pub(super) fn generate(dir: &super::Output, target: ClientTarget) -> Test {
    let mut routes = WorthHttpRouter::<Directory>::new();
    routes.query::<Labels, Page>("/labels")?;
    let contract = routes.client_contract()?;
    contract.plan(target)?.sync_dir(dir.0.join("awkward"))?;
    let spec = contract.plan(ClientTarget::OpenApi)?;
    let doc: serde_json::Value =
        serde_json::from_str(spec.files().get("openapi.json").ok_or("spec")?)?;
    let fields=doc.pointer("/paths/~1labels/get/responses/200/content/application~1json/schema/items/properties/fields/properties").ok_or("fields")?;
    assert!(fields.get(KEY).is_some());
    assert_eq!(
        fields.pointer("/bool/maximum"),
        Some(&serde_json::json!(i32::MAX))
    );
    Ok(())
}
