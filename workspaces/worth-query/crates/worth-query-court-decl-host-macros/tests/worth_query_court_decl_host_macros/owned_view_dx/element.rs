//! Elements are drawn, found under their sketch, and written through the
//! target the found element mints.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedEntity, ObservedTarget, OperationHandler, Reading,
    View, WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget,
};

use super::schema::*;
use super::{execution, Failure};

pub struct ElementHandler;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = DrawInput, operation = DrawOp, binding = DrawBinding,
    delivery = ElementsDrawn, result = UnitApplicationValueBinding,
    decision = DrawnOn, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
        creates: [Element];
        writes_records: [ElementFacts];
        reads_one_of: [SolveCases];
        writes_one_of: [SolveCases];
        links: [ElementOf];
    )
)]
pub struct Draw {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub keys: Vec<String>,
}

type DrawnOn = WorthQueryInvariantMutationTarget<SketchSchema, Sketch>;

/// Rewrites the row of the element holding `from`, so it holds `to`.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = RenameInput, operation = RenameOp, binding = RenameBinding,
    delivery = ElementRenamed, result = UnitApplicationValueBinding,
    decision = RenamedElement, program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id];
        reads_records: [ElementFacts];
        read_relations: [ElementOf];
        writes_records: [ElementFacts];
    )
)]
pub struct Rename {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub from: String,
    pub to: String,
    pub degree: u64,
}

pub struct RenamedElement(ObservedTarget<Element>);

/// Attaches a certificate to the element holding `key` and constrains it.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = SolveElementInput, operation = SolveElementOp, binding = SolveElementBinding,
    delivery = ElementSolved, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Element>, program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id, ElementRow::COL.key];
        read_relations: [ElementOf];
        reads_one_of: [SolveCases];
        writes_one_of: [SolveCases];
    )
)]
pub struct SolveElement {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub key: String,
    pub certificate: Vec<u8>,
}

/// Retires a sketch and cascades through its owned elements (`Solve::Unsolved`
/// and `Solve::Constrained`).
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = RetireSketchInput, operation = RetireSketchOp, binding = RetireSketchBinding,
    delivery = SketchRetired, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Sketch>, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
        unlinks: [ElementOf];
        deletes: [Sketch, Element];
    )
)]
pub struct RetireSketch {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
}

pub type Decision<'a> = View<'a, Records, Reading<'a>>;

pub fn sketch(view: &mut Decision<'_>, sketch: u64) -> Result<ObservedEntity<Sketch>, Failure> {
    let id = SketchRow::COL.id.checked().map_err(execution)?;
    view.resolve(id, sketch).map_err(execution)
}

/// The element holding `key` under `sketch`, which the court knows is drawn.
fn drawn<B: ApplicationMutationBinding<SketchSchema>>(
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, B>,
    of: u64,
    key: &String,
    read: impl FnOnce(&mut Decision<'_>, &ObservedEntity<Element>) -> Result<(), Failure>,
) -> Result<ObservedTarget<Element>, Failure> {
    let mut view = reader.fragment(Records).map_err(execution)?;
    let sketch = sketch(&mut view, of)?;
    let element = view
        .owned_child_by_key(&sketch, ElementOf, key)
        .map_err(execution)?
        .ok_or_else(|| execution(std::io::Error::other("the sketch holds no such element")))?;
    read(&mut view, &element)?;
    view.target(&element).map_err(execution)
}

impl OperationHandler<SketchSchema, DrawBinding> for ElementHandler {
    fn decide(
        &self,
        input: &Draw,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, DrawBinding>,
    ) -> Result<DrawnOn, Failure> {
        let sketch = reader
            .resolve_entity(SketchRow::COL.id, input.sketch)
            .map_err(execution)?;
        reader.mutation_target(&sketch).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &Draw,
        decision: DrawnOn,
        writer: &mut CandidateWriter<'_, SketchSchema, DrawBinding>,
    ) -> Result<(), Failure> {
        let sketch = writer.projected_entity(&decision).map_err(execution)?;
        for key in &input.keys {
            let name =
                WorthQueryApplicationEntityKey::new(format!("element-{}-{key}", input.sketch))
                    .map_err(execution)?;
            let element = writer
                .create_entity_in_context(&sketch, Element::reference(), name)
                .map_err(execution)?
                .for_fragment();
            let mut view = writer.fragment(Records).map_err(execution)?;
            let row = ElementRow {
                key: key.clone(),
                degree: 1,
            };
            view.write(&element, ElementFacts, &row, &mut |_, _| Ok(()))
                .map_err(execution)?;
            view.write_one_of(&element, &Solve::Unsolved, &mut |_, _| Ok(()))
                .map_err(execution)?;
            view.link(&element, ElementOf, &sketch.for_fragment())
                .map_err(execution)?;
        }
        Ok(())
    }
}

impl OperationHandler<SketchSchema, RenameBinding> for ElementHandler {
    fn decide(
        &self,
        input: &Rename,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, RenameBinding>,
    ) -> Result<RenamedElement, Failure> {
        drawn(reader, input.sketch, &input.from, |view, element| {
            view.read(element, ElementFacts, &mut |_, _| Ok(()))
                .map(drop)
                .map_err(execution)
        })
        .map(RenamedElement)
    }
    fn build_candidate(
        &self,
        input: &Rename,
        decision: RenamedElement,
        writer: &mut CandidateWriter<'_, SketchSchema, RenameBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let element = view.target(&decision.0).map_err(execution)?;
        let row = ElementRow {
            key: input.to.clone(),
            degree: input.degree,
        };
        view.write(&element, ElementFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}

impl OperationHandler<SketchSchema, SolveElementBinding> for ElementHandler {
    fn decide(
        &self,
        input: &SolveElement,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, SolveElementBinding>,
    ) -> Result<ObservedTarget<Element>, Failure> {
        drawn(reader, input.sketch, &input.key, |view, element| {
            view.read(element, SolveCases, &mut |_, _| Ok(()))
                .map(drop)
                .map_err(execution)
        })
    }
    fn build_candidate(
        &self,
        input: &SolveElement,
        decision: ObservedTarget<Element>,
        writer: &mut CandidateWriter<'_, SketchSchema, SolveElementBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let element = view.target(&decision).map_err(execution)?;
        let field = content_field(solve_cases::ConstrainedRow::COL.certificate, Certificate);
        let certificate = view
            .attach_content(&element, field, &input.certificate)
            .map_err(execution)?;
        let solve = Solve::Constrained { certificate };
        view.write_one_of(&element, &solve, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}

impl OperationHandler<SketchSchema, RetireSketchBinding> for ElementHandler {
    fn decide(
        &self,
        input: &RetireSketch,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, RetireSketchBinding>,
    ) -> Result<ObservedTarget<Sketch>, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = sketch(&mut view, input.sketch)?;
        view.observe(&sketch).map_err(execution)?;
        view.target(&sketch).map_err(execution)
    }

    fn build_candidate(
        &self,
        _: &RetireSketch,
        decision: ObservedTarget<Sketch>,
        writer: &mut CandidateWriter<'_, SketchSchema, RetireSketchBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let sketch = view.target(&decision).map_err(execution)?;
        view.delete(&sketch).map_err(execution)
    }
}
