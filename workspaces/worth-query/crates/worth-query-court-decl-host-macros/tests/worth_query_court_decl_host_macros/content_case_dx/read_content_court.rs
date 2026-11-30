//! A fragment decision needs the content column's own read grant.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::RecordSelection, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, FragmentDenial, OperationHandler,
};

use super::schema::*;
use super::sketch::{SketchHandler, SolveInput};
use super::{execution, refused_fragment, Failure, Sketches, Store};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    input = InspectWithoutOutlineInput,
    operation = InspectWithoutOutlineOp, binding = InspectWithoutOutlineBinding,
    delivery = SketchInspectedWithoutOutline, result = UnitApplicationValueBinding,
    decision = (), program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
    )
)]
pub struct InspectWithoutOutline {
    #[worth_query(scope = SketchRow::COL.id)]
    sketch: u64,
}

impl OperationHandler<SketchSchema, InspectWithoutOutlineBinding> for SketchHandler {
    fn decide(
        &self,
        input: &InspectWithoutOutline,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, InspectWithoutOutlineBinding>,
    ) -> Result<(), Failure> {
        let id = SketchRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = view.resolve(id, input.sketch).map_err(execution)?;
        view.read_content(&sketch, content_field(ProfileRow::COL.outline, Certificate))
            .map_err(execution)?;
        Ok(())
    }

    fn build_candidate(
        &self,
        _: &InspectWithoutOutline,
        _: (),
        _: &mut CandidateWriter<'_, SketchSchema, InspectWithoutOutlineBinding>,
    ) -> Result<(), Failure> {
        Ok(())
    }
}

#[test]
fn reading_content_without_its_column_grant_is_a_content_read_denial() {
    let sketches = Sketches::open(Store::Memory, "missing-read-grant");
    sketches.create(11, b"outline", SolveInput::Unsolved);
    assert_eq!(sketches.content(11).outline, b"outline");

    let denial = sketches
        .session()
        .run(InspectWithoutOutline { sketch: 11 })
        .expect_err("resolving a sketch does not grant access to its outline");
    assert!(matches!(
        refused_fragment(&denial),
        FragmentDenial::ContentRead(_)
    ));
}
