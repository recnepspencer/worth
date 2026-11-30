//! A sketch is created, re-solved and read back through fragment views only.
//! Content is attached first; the row or case write then carries its reference.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::*, *},
    worth_query_identity, worth_query_structured_value_binding, WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateEntity, CandidateWriter, DecisionReader, ObservedTarget, OperationHandler,
};

use super::schema::*;
use super::{execution, Failure};

/// A solve as the caller states it: certificate bytes, not a reference.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum SolveInput {
    Unsolved,
    Constrained {
        degrees_of_freedom: u64,
        certificate: Vec<u8>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    input = CreateSketchInput, operation = CreateSketchOp, binding = CreateSketchBinding,
    delivery = SketchCreated, result = UnitApplicationValueBinding,
    decision = (), program, principal_only,
    access(
        read_entities: [Drawing];
        read_fields: [DrawingRow::COL.id];
        creates: [Sketch];
        writes_records: [SketchFacts, ProfileFacts];
        reads_one_of: [SolveCases];
        writes_one_of: [SolveCases];
    )
)]
pub struct CreateSketch {
    #[worth_query(scope = DrawingRow::COL.id)]
    pub drawing: u64,
    pub sketch: u64,
    pub outline: Vec<u8>,
    pub solve: SolveInput,
}

/// Replaces the solve through the access `writes_one_of` installs.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    input = SolveSketchInput, operation = SolveSketchOp, binding = SolveSketchBinding,
    delivery = SketchSolved, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Sketch>, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
        reads_one_of: [SolveCases];
        writes_one_of: [SolveCases];
    )
)]
pub struct SolveSketch {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub solve: SolveInput,
    pub clear_first: bool,
}

/// The same replacement over an operation that may write and clear every
/// part of the group except the certificate column.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    input = UncertifiedInput, operation = UncertifiedOp, binding = UncertifiedBinding,
    delivery = SketchUncertified, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Sketch>, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
        reads_one_of: [SolveCases];
        writes: [solve_cases::ConstrainedRow::COL.degrees_of_freedom];
        writes_records: [solve_cases::UnsolvedAspect];
        removes: [solve_cases::UnsolvedAspect, solve_cases::ConstrainedAspect];
    )
)]
pub struct SolveWithoutCertificate {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub solve: SolveInput,
}

/// The bytes a sketch's content columns reference, read in the decision.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct SketchContent {
    pub outline: Vec<u8>,
    pub certificate: Option<Vec<u8>>,
}
worth_query_structured_value_binding!(pub SketchContentBinding for SketchContent {
    identity: worth_query_identity!(SOLVE, body)
});

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    input = InspectSketchInput, operation = InspectSketchOp, binding = InspectSketchBinding,
    delivery = SketchInspected, result = SketchContentBinding,
    decision = SketchContent, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id, ProfileRow::COL.outline];
        reads_one_of: [SolveCases];
    )
)]
pub struct InspectSketch {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
}

pub struct SketchHandler;

type Writing<'a> = worth_query_host::facade::primary_graph::View<
    'a,
    Records,
    worth_query_host::facade::primary_graph::Writing<'a>,
>;

/// Attaches the certificate, if any, and switches the solve in one transition.
fn write_solve(
    view: &mut Writing<'_>,
    sketch: &CandidateEntity<Sketch>,
    solve: &SolveInput,
) -> Result<(), Failure> {
    let solve = match solve {
        SolveInput::Unsolved => Solve::Unsolved,
        SolveInput::Constrained {
            degrees_of_freedom,
            certificate,
        } => Solve::Constrained {
            degrees_of_freedom: *degrees_of_freedom,
            certificate: view
                .attach_content(
                    sketch,
                    content_field(solve_cases::ConstrainedRow::COL.certificate, Certificate),
                    certificate,
                )
                .map_err(execution)?,
        },
    };
    view.write_one_of(sketch, &solve, &mut |_, _| Ok(()))
        .map_err(execution)
}

fn observed<B: ApplicationMutationBinding<SketchSchema>>(
    sketch: u64,
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, B>,
) -> Result<ObservedTarget<Sketch>, Failure> {
    let id = SketchRow::COL.id.checked().map_err(execution)?;
    let mut view = reader.fragment(Records).map_err(execution)?;
    let sketch = view.resolve(id, sketch).map_err(execution)?;
    view.read(&sketch, SolveCases, &mut |_, _| Ok(()))
        .map_err(execution)?;
    view.target(&sketch).map_err(execution)
}

impl OperationHandler<SketchSchema, CreateSketchBinding> for SketchHandler {
    fn decide(
        &self,
        input: &CreateSketch,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, CreateSketchBinding>,
    ) -> Result<(), Failure> {
        let id = DrawingRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        view.resolve(id, input.drawing).map_err(execution)?;
        Ok(())
    }
    fn build_candidate(
        &self,
        input: &CreateSketch,
        _: (),
        writer: &mut CandidateWriter<'_, SketchSchema, CreateSketchBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let key = format!("sketch-{}", input.sketch);
        let sketch = view.create(Sketch, &key).map_err(execution)?;
        let row = SketchRow { id: input.sketch };
        view.write(&sketch, SketchFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)?;
        let outline = view
            .attach_content(
                &sketch,
                content_field(ProfileRow::COL.outline, Certificate),
                &input.outline,
            )
            .map_err(execution)?;
        let profile = ProfileRow { outline };
        view.write(&sketch, ProfileFacts, &profile, &mut |_, _| Ok(()))
            .map_err(execution)?;
        write_solve(&mut view, &sketch, &input.solve)
    }
}

macro_rules! solve_handler {
    ($action:ty, $binding:ty, $clear_first:expr) => {
        impl OperationHandler<SketchSchema, $binding> for SketchHandler {
            fn decide(
                &self,
                input: &$action,
                reader: &mut DecisionReader<'_, '_, '_, SketchSchema, $binding>,
            ) -> Result<ObservedTarget<Sketch>, Failure> {
                observed(input.sketch, reader)
            }
            fn build_candidate(
                &self,
                input: &$action,
                decision: ObservedTarget<Sketch>,
                writer: &mut CandidateWriter<'_, SketchSchema, $binding>,
            ) -> Result<(), Failure> {
                let mut view = writer.fragment(Records).map_err(execution)?;
                let sketch = view.target(&decision).map_err(execution)?;
                if ($clear_first)(input) {
                    write_solve(&mut view, &sketch, &SolveInput::Unsolved)?;
                }
                write_solve(&mut view, &sketch, &input.solve)
            }
        }
    };
}
solve_handler!(SolveSketch, SolveSketchBinding, |input: &SolveSketch| input
    .clear_first);
solve_handler!(
    SolveWithoutCertificate,
    UncertifiedBinding,
    |_: &SolveWithoutCertificate| false
);

impl OperationHandler<SketchSchema, InspectSketchBinding> for SketchHandler {
    fn decide(
        &self,
        input: &InspectSketch,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, InspectSketchBinding>,
    ) -> Result<SketchContent, Failure> {
        let id = SketchRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = view.resolve(id, input.sketch).map_err(execution)?;
        let missing = || execution(std::io::Error::other("required content is absent"));
        let outline = view
            .read_content(&sketch, content_field(ProfileRow::COL.outline, Certificate))
            .map_err(execution)?
            .ok_or_else(missing)?;
        let certificate = match view.read(&sketch, SolveCases, &mut |_, _| Ok(())) {
            Ok(Solve::Unsolved) => None,
            Ok(Solve::Constrained { certificate, .. }) => {
                let field = solve_cases::ConstrainedRow::COL.certificate;
                let content = view
                    .read_content(&sketch, content_field(field, Certificate))
                    .map_err(execution)?
                    .ok_or_else(missing)?;
                // The case row and the content door name the same frame.
                assert_eq!(content.identity(), certificate);
                Some(content.payload().to_vec())
            }
            Err(cause) => return Err(execution(cause)),
        };
        Ok(SketchContent {
            outline: outline.payload().to_vec(),
            certificate,
        })
    }
    fn build_candidate(
        &self,
        _: &InspectSketch,
        content: SketchContent,
        _: &mut CandidateWriter<'_, SketchSchema, InspectSketchBinding>,
    ) -> Result<SketchContent, Failure> {
        Ok(content)
    }
}
