//! The owner's actions: two change elements an outline is derived from, and one
//! changes a stamp no outline reads. Each settles the outline it couples.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_program::{
        ApplicationFixedActionDelivery, ApplicationFixedDeliveryMode, ApplicationNoProjection,
    },
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedTarget, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget,
};

use super::program::OutlineTree;
use super::schema::*;
use super::{execution, Failure};

pub struct ElementHandler;

/// Every action settles the outline of its sketch before it commits.
pub type SettlesOutline = ApplicationFixedDeliveryMode<OutlineTree, ApplicationNoProjection>;

macro_rules! settles_outline {
    ($($delivery:ident: $binding:ident),*) => {$(
        impl ApplicationFixedActionDelivery<SketchSchema, $binding> for $delivery {
            type Root = OutlineTree;
            type Projection = ApplicationNoProjection;
        }
    )*};
}
settles_outline!(ElementsDrawn: DrawBinding, ElementSolved: SolveElementBinding, SketchStamped: StampBinding);

type DrawnOn = WorthQueryInvariantMutationTarget<SketchSchema, Sketch>;

/// Creates unsolved elements, each of the degree its key is listed at from one.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = DrawInput, operation = DrawOp, binding = DrawBinding,
    delivery = ElementsDrawn, delivery_mode = SettlesOutline, result = UnitApplicationValueBinding,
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

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Solved {
    Approximate(u64),
    Constrained(Vec<u8>),
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = SolveElementInput, operation = SolveElementOp, binding = SolveElementBinding,
    delivery = ElementSolved, delivery_mode = SettlesOutline, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Element>, program, principal_only,
    access(
        read_entities: [Sketch, Element, Outline];
        read_fields: [SketchRow::COL.id, ElementRow::COL.key, OutlineRow::COL.sketch, OutlineRow::COL.runs];
        read_relations: [ElementOf];
        reads_one_of: [SolveCases];
        writes_one_of: [SolveCases];
    )
)]
pub struct SolveElement {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub key: String,
    pub solved: Solved,
    pub expected_outline_runs: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = StampInput, operation = StampOp, binding = StampBinding,
    delivery = SketchStamped, delivery_mode = SettlesOutline, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Sketch>, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
        reads_records: [StampFacts];
        writes_records: [StampFacts];
    )
)]
pub struct Stamp {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub stamp: u64,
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
        for (key, degree) in input.keys.iter().zip(1..) {
            let name =
                WorthQueryApplicationEntityKey::new(format!("element-{}-{key}", input.sketch))
                    .map_err(execution)?;
            let element = writer
                .create_entity_in_context(&sketch, Element::reference(), name)
                .map_err(execution)?;
            let fragment_element = element.for_fragment();
            let mut view = writer.fragment(Records).map_err(execution)?;
            let row = ElementRow {
                key: key.clone(),
                degree,
            };
            view.write(&fragment_element, ElementFacts, &row, &mut |_, _| Ok(()))
                .map_err(execution)?;
            view.write_one_of(&fragment_element, &Solve::Unsolved, &mut |_, _| Ok(()))
                .map_err(execution)?;
            let link = writer
                .link_for_initialization(
                    ElementOf::reference(),
                    format!("element-of-{}-{key}", input.sketch),
                    &element,
                    &sketch,
                )
                .map_err(execution)?;
            writer
                .initialize_relation_field(
                    &link,
                    element_position(),
                    ApplicationEncodedScalarValue::try_new(degree).map_err(execution)?,
                )
                .map_err(execution)?;
        }
        Ok(())
    }
}

impl OperationHandler<SketchSchema, SolveElementBinding> for ElementHandler {
    fn decide(
        &self,
        input: &SolveElement,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, SolveElementBinding>,
    ) -> Result<ObservedTarget<Element>, Failure> {
        if let Some(expected_runs) = input.expected_outline_runs {
            let outline = reader
                .resolve_entity(OutlineRow::COL.sketch, input.sketch)
                .map_err(execution)?;
            let runs = reader
                .field(&outline, OutlineRow::COL.runs)
                .map_err(execution)?;
            assert_eq!(
                runs,
                Some(expected_runs),
                "the earlier stage settled its outline"
            );
        }
        let id = SketchRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = view.resolve(id, input.sketch).map_err(execution)?;
        let element = view
            .owned_child_by_key(&sketch, ElementOf, &input.key)
            .map_err(execution)?
            .ok_or_else(|| execution(std::io::Error::other("the sketch holds no such element")))?;
        view.read(&element, SolveCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&element).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &SolveElement,
        decision: ObservedTarget<Element>,
        writer: &mut CandidateWriter<'_, SketchSchema, SolveElementBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let element = view.target(&decision).map_err(execution)?;
        let solve = match &input.solved {
            Solved::Approximate(degree) => Solve::Approximate { degree: *degree },
            Solved::Constrained(bytes) => {
                let field =
                    content_field(solve_cases::ConstrainedRow::COL.certificate, Certificate);
                let certificate = view
                    .attach_content(&element, field, bytes)
                    .map_err(execution)?;
                Solve::Constrained { certificate }
            }
        };
        view.write_one_of(&element, &solve, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}

impl OperationHandler<SketchSchema, StampBinding> for ElementHandler {
    fn decide(
        &self,
        input: &Stamp,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, StampBinding>,
    ) -> Result<ObservedTarget<Sketch>, Failure> {
        let id = SketchRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = view.resolve(id, input.sketch).map_err(execution)?;
        view.read(&sketch, StampFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&sketch).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &Stamp,
        decision: ObservedTarget<Sketch>,
        writer: &mut CandidateWriter<'_, SketchSchema, StampBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let sketch = view.target(&decision).map_err(execution)?;
        let row = StampRow { stamp: input.stamp };
        view.write(&sketch, StampFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}
