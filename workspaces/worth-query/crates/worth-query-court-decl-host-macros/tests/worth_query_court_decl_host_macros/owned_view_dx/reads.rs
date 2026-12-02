//! What a decision reads of a sketch's elements: one by key, all in order, and
//! a stamp that commits only while its read still holds.
use std::cell::RefCell;

use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::*, worth_query_identity, worth_query_structured_value_binding,
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedTarget, OperationHandler,
};

use super::element::{sketch, ElementHandler};
use super::schema::*;
use super::{execution, Failure};

/// Whether the sketch holds the key, and the holder's certificate.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum Found {
    Absent,
    Unsolved,
    Constrained(Vec<u8>),
}
worth_query_structured_value_binding!(pub FoundBinding for Found {
    identity: worth_query_identity!(OWNED_VIEW, body)
});

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = InspectElementInput, operation = InspectElementOp, binding = InspectElementBinding,
    delivery = ElementInspected, result = FoundBinding,
    decision = Found, program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id, ElementRow::COL.key];
        read_relations: [ElementOf];
        reads_one_of: [SolveCases];
    )
)]
pub struct InspectElement {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub key: String,
}

/// One sketch's keys in the order each reader returned its children.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub view: Vec<String>,
    pub decision_reader: Vec<String>,
}
worth_query_structured_value_binding!(pub ListedBinding for Listed {
    identity: worth_query_identity!(OWNED_VIEW, result)
});

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = ListElementsInput, operation = ListElementsOp, binding = ListElementsBinding,
    delivery = ElementsListed, result = ListedBinding,
    decision = Listed, program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id];
        reads_records: [ElementFacts];
        read_relations: [ElementOf];
    )
)]
pub struct ListElements {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
}

worth_query_structured_value_binding!(pub ElementCountBinding for u64 {
    identity: "owned-view.dx.v1.element-count"
});

/// Counts live `Element` entities holding `key` across the whole store,
/// independent of any owning `Sketch`.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = CountElementsInput, operation = CountElementsOp, binding = CountElementsBinding,
    delivery = ElementsCounted, result = ElementCountBinding,
    decision = u64, program, principal_only,
    access(
        read_entities: [Owner, Element];
        read_fields: [OwnerRow::COL.id, ElementRow::COL.key];
    )
)]
pub struct CountElements {
    #[worth_query(scope = OwnerRow::COL.id)]
    pub owner: u64,
    pub key: String,
}

/// The children a stamp decides on.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Sought {
    Key(String),
    All,
}

/// Reads children, then writes only the sketch's stamp.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = StampInput, operation = StampOp, binding = StampBinding,
    delivery = SketchStamped, result = UnitApplicationValueBinding,
    decision = StampedSketch, program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id, ElementRow::COL.key];
        reads_records: [StampFacts];
        read_relations: [ElementOf];
        writes_records: [StampFacts];
    )
)]
pub struct Stamp {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub sought: Sought,
}

pub struct StampedSketch {
    sketch: ObservedTarget<Sketch>,
    stamp: u64,
}

type Race = Option<Box<dyn FnOnce()>>;

thread_local! {
    static RACE: RefCell<Race> = const { RefCell::new(None) };
}

/// Runs `competitor` between this thread's next stamp decision and its commit.
pub fn race_next_stamp_on_this_thread(competitor: impl FnOnce() + 'static) {
    RACE.with(|race| *race.borrow_mut() = Some(Box::new(competitor)));
}

impl OperationHandler<SketchSchema, InspectElementBinding> for ElementHandler {
    fn decide(
        &self,
        input: &InspectElement,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, InspectElementBinding>,
    ) -> Result<Found, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = sketch(&mut view, input.sketch)?;
        let element = view
            .owned_child_by_key(&sketch, ElementOf, &input.key)
            .map_err(execution)?;
        let Some(element) = element else {
            return Ok(Found::Absent);
        };
        let solve = view
            .read(&element, SolveCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        let Solve::Constrained { certificate } = solve else {
            return Ok(Found::Unsolved);
        };
        let field = solve_cases::ConstrainedRow::COL.certificate;
        let content = view
            .read_content(&element, content_field(field, Certificate))
            .map_err(execution)?
            .ok_or_else(|| execution(std::io::Error::other("the certificate is absent")))?;
        assert_eq!(content.identity(), certificate);
        Ok(Found::Constrained(content.payload().to_vec()))
    }
    fn build_candidate(
        &self,
        _: &InspectElement,
        found: Found,
        _: &mut CandidateWriter<'_, SketchSchema, InspectElementBinding>,
    ) -> Result<Found, Failure> {
        Ok(found)
    }
}

impl OperationHandler<SketchSchema, ListElementsBinding> for ElementHandler {
    fn decide(
        &self,
        input: &ListElements,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, ListElementsBinding>,
    ) -> Result<Listed, Failure> {
        let owner = reader
            .resolve_entity(SketchRow::COL.id, input.sketch)
            .map_err(execution)?;
        let mut decision_reader = Vec::new();
        for child in reader
            .owned_children(ElementOf, &owner)
            .map_err(execution)?
        {
            let key = reader
                .field(&child, ElementRow::COL.key)
                .map_err(execution)?;
            decision_reader.push(key.expect("an element has a key"));
        }
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = sketch(&mut view, input.sketch)?;
        let mut keys = Vec::new();
        for child in view.owned_children(&sketch, ElementOf).map_err(execution)? {
            let row = view
                .read(&child, ElementFacts, &mut |_, _| Ok(()))
                .map_err(execution)?;
            keys.push(row.key);
        }
        Ok(Listed {
            view: keys,
            decision_reader,
        })
    }
    fn build_candidate(
        &self,
        _: &ListElements,
        listed: Listed,
        _: &mut CandidateWriter<'_, SketchSchema, ListElementsBinding>,
    ) -> Result<Listed, Failure> {
        Ok(listed)
    }
}

impl OperationHandler<SketchSchema, CountElementsBinding> for ElementHandler {
    fn decide(
        &self,
        input: &CountElements,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, CountElementsBinding>,
    ) -> Result<u64, Failure> {
        let held = reader
            .select_entities(ElementRow::COL.key, input.key.clone(), 64)
            .map_err(execution)?;
        Ok(held.len() as u64)
    }
    fn build_candidate(
        &self,
        _: &CountElements,
        count: u64,
        _: &mut CandidateWriter<'_, SketchSchema, CountElementsBinding>,
    ) -> Result<u64, Failure> {
        Ok(count)
    }
}

impl OperationHandler<SketchSchema, StampBinding> for ElementHandler {
    fn decide(
        &self,
        input: &Stamp,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, StampBinding>,
    ) -> Result<StampedSketch, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let sketch = sketch(&mut view, input.sketch)?;
        match &input.sought {
            Sought::Key(key) => view
                .owned_child_by_key(&sketch, ElementOf, key)
                .map(drop)
                .map_err(execution)?,
            Sought::All => view
                .owned_children(&sketch, ElementOf)
                .map(drop)
                .map_err(execution)?,
        }
        let row = view
            .read(&sketch, StampFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        Ok(StampedSketch {
            sketch: view.target(&sketch).map_err(execution)?,
            stamp: row.stamp,
        })
    }
    fn build_candidate(
        &self,
        _: &Stamp,
        decision: StampedSketch,
        writer: &mut CandidateWriter<'_, SketchSchema, StampBinding>,
    ) -> Result<(), Failure> {
        if let Some(competitor) = RACE.with(|race| race.borrow_mut().take()) {
            competitor();
        }
        let mut view = writer.fragment(Records).map_err(execution)?;
        let sketch = view.target(&decision.sketch).map_err(execution)?;
        let row = StampRow {
            stamp: decision.stamp + 1,
        };
        view.write(&sketch, StampFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}
