//! One description of a sketch's elements, read through any basis's fragment
//! view: every read the two producer doors promise, in one place.
use worth_query_decl::facade::application_schema::content_field;
use worth_query_host::facade::primary_graph::{FragmentDenial, Inspecting, ObservedEntity, View};

use super::schema::*;

pub type Door<'a, Basis> = View<'a, Records, Inspecting<'a, Basis>>;

/// Each owned element in canonical order, as `sketch/key#degree=solve`. The degree is
/// the element's found again by key, so a wrong seek shows in the text.
pub fn elements<Basis>(
    view: &mut Door<'_, Basis>,
    sketch: &ObservedEntity<Sketch, Basis>,
) -> Result<String, FragmentDenial> {
    let absent = view.owned_child_by_key(sketch, ElementOf, &"absent".to_owned())?;
    assert!(absent.is_none(), "no element is drawn under this key");
    let mut described = Vec::new();
    for element in view.owned_children(sketch, ElementOf)? {
        let key = view.read(&element, ElementFacts, &mut |_, _| Ok(()))?.key;
        let found = view
            .owned_child_by_key(sketch, ElementOf, &key)?
            .expect("a listed child is found by its key");
        let degree = view.read(&found, ElementFacts, &mut |_, _| Ok(()))?.degree;
        let solve = match view.read(&element, SolveCases, &mut |_, _| Ok(()))? {
            Solve::Unsolved => "unsolved".to_owned(),
            Solve::Approximate { degree } => format!("approximate {degree}"),
            Solve::Constrained { certificate } => {
                let field = solve_cases::ConstrainedRow::COL.certificate;
                let content = view
                    .read_content(&element, content_field(field, Certificate))?
                    .expect("a constrained element stores its certificate");
                assert_eq!(content.identity(), certificate);
                format!("constrained {}", String::from_utf8_lossy(content.payload()))
            }
        };
        let owners = view.relations_from(&element, ElementOf)?;
        let [owner] = owners.as_slice() else {
            panic!("an element has exactly one sketch");
        };
        let id = view.read(owner, SketchFacts, &mut |_, _| Ok(()))?.id;
        described.push(format!("{id}/{key}#{degree}={solve}"));
    }
    Ok(described.join(", "))
}
