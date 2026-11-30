//! Read-only content can be initialized and refuses attachment on an existing row.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::RecordSelection, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, FragmentDenial, ObservedTarget, OperationHandler,
};

use super::schema::*;
use super::sketch::{SketchHandler, SolveInput};
use super::{execution, Failure, Sketches, Store};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    input = EditSolveInput, operation = EditSolveOp, binding = EditSolveBinding,
    delivery = SketchSolveEdited, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Sketch>, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id, ProfileRow::COL.outline];
        creates: [Sketch];
        writes_records: [ProfileFacts];
        reads_one_of: [SolveCases];
        writes_one_of: [SolveCases];
    )
)]
pub struct EditSolve {
    #[worth_query(scope = SketchRow::COL.id)]
    sketch: u64,
}

impl OperationHandler<SketchSchema, EditSolveBinding> for SketchHandler {
    fn decide(
        &self,
        input: &EditSolve,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, EditSolveBinding>,
    ) -> Result<ObservedTarget<Sketch>, Failure> {
        let id = SketchRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = view.resolve(id, input.sketch).map_err(execution)?;
        view.read_content(&sketch, content_field(ProfileRow::COL.outline, Certificate))
            .map_err(execution)?
            .expect("the committed outline is observable");
        view.read(&sketch, SolveCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&sketch).map_err(execution)
    }

    fn build_candidate(
        &self,
        _: &EditSolve,
        decision: ObservedTarget<Sketch>,
        writer: &mut CandidateWriter<'_, SketchSchema, EditSolveBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let sketch = view.target(&decision).map_err(execution)?;
        let denial = view
            .attach_content(
                &sketch,
                content_field(ProfileRow::COL.outline, Certificate),
                &b"unreferenced-outline".to_vec(),
            )
            .expect_err("an existing sketch's read-only outline cannot be attached");
        assert!(matches!(denial, FragmentDenial::ReadOnly { .. }));

        view.write_one_of(&sketch, &Solve::Unsolved, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}

#[test]
fn refusing_attachment_to_an_existing_read_only_column_leaves_the_candidate_clean() {
    let sketches = Sketches::open(Store::Memory, "read-only-outline");
    sketches.create(
        13,
        b"initial-outline",
        SolveInput::Constrained {
            degrees_of_freedom: 0,
            certificate: b"initial-certificate".to_vec(),
        },
    );
    assert_eq!(sketches.content(13).outline, b"initial-outline");

    sketches
        .session()
        .run(EditSolve { sketch: 13 })
        .expect("the valid write commits after handling the refusal");
    assert_eq!(sketches.view(13).solve, Solve::Unsolved);
    assert_eq!(sketches.content(13).outline, b"initial-outline");
}
