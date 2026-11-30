//! One read through each door, under full access and under access that omits
//! the relation or its key column.
use std::cell::RefCell;

use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedEntity, OperationHandler,
};

use super::element::{sketch, Decision, ElementHandler};
use super::schema::*;
use super::{execution, Failure};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Door {
    ByKey,
    All,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Asked {
    /// The owned relation, with a key of its column's type.
    Owned,
    /// A relation that owns nothing, between the same entities.
    Unowned,
    /// The owned relation, with a key of another type the fragment binds.
    MistypedKey,
    /// The owned relation, under an owner another Home observed.
    OwnerOfAnotherHome,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = ProbeInput, operation = ProbeOp, binding = ProbeBinding,
    delivery = SketchProbed, result = UnitApplicationValueBinding,
    decision = (), program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id, ElementRow::COL.key];
        read_relations: [ElementOf, Datum];
    )
)]
pub struct Probe {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub door: Door,
    pub asked: Asked,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = UngrantedRelationInput, operation = UngrantedRelationOp,
    binding = UngrantedRelationBinding, delivery = RelationProbed,
    result = UnitApplicationValueBinding, decision = (), program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id, ElementRow::COL.key];
    )
)]
pub struct ProbeUngrantedRelation {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub door: Door,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OWNED_VIEW, member,
    input = UngrantedKeyInput, operation = UngrantedKeyOp, binding = UngrantedKeyBinding,
    delivery = KeyProbed, result = UnitApplicationValueBinding,
    decision = (), program, principal_only,
    access(
        read_entities: [Sketch, Element];
        read_fields: [SketchRow::COL.id];
        read_relations: [ElementOf];
    )
)]
pub struct ProbeUngrantedKey {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
    pub door: Door,
}

thread_local! {
    static OBSERVED_SKETCH: RefCell<Option<ObservedEntity<Sketch>>> = const { RefCell::new(None) };
}

/// Whether a probe on this thread has left the sketch it observed behind.
pub fn observed_a_sketch_on_this_thread() -> bool {
    OBSERVED_SKETCH.with(|observed| observed.borrow().is_some())
}

/// Every element the probes look for, drawn by the court.
pub const PROBED_KEY: &str = "line";

fn probe<B: ApplicationMutationBinding<SketchSchema>>(
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, B>,
    of: u64,
    door: Door,
    asked: Asked,
) -> Result<(), Failure> {
    let mut view = reader.fragment(Records).map_err(execution)?;
    let owner = match asked {
        Asked::OwnerOfAnotherHome => OBSERVED_SKETCH
            .with(|observed| observed.borrow_mut().take())
            .expect("another Home observed a sketch on this thread"),
        _ => sketch(&mut view, of)?,
    };
    match asked {
        Asked::Unowned => read(&mut view, &owner, Datum, door, &PROBED_KEY.to_owned())?,
        Asked::MistypedKey => read(&mut view, &owner, ElementOf, door, &7_u64)?,
        Asked::Owned | Asked::OwnerOfAnotherHome => {
            read(&mut view, &owner, ElementOf, door, &PROBED_KEY.to_owned())?
        }
    }
    OBSERVED_SKETCH.with(|observed| *observed.borrow_mut() = Some(owner));
    Ok(())
}

fn read<R, Key, EP, RP>(
    view: &mut Decision<'_>,
    owner: &ObservedEntity<Sketch>,
    relation: R,
    door: Door,
    key: &Key,
) -> Result<(), Failure>
where
    R: RelationFrom<To = Sketch> + In<<Records as Fragment>::Members, (EP, RP), (Records, R::From)>,
    Key: 'static,
    Codecs: Scalar<Key>,
{
    match door {
        Door::ByKey => {
            let child = view
                .owned_child_by_key(owner, relation, key)
                .map_err(execution)?;
            assert!(child.is_some(), "the probed element is drawn");
        }
        Door::All => {
            let children = view.owned_children(owner, relation).map_err(execution)?;
            assert_eq!(children.len(), 1, "the probed element is drawn");
        }
    }
    Ok(())
}

impl OperationHandler<SketchSchema, ProbeBinding> for ElementHandler {
    fn decide(
        &self,
        input: &Probe,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, ProbeBinding>,
    ) -> Result<(), Failure> {
        probe(reader, input.sketch, input.door, input.asked)
    }
    fn build_candidate(
        &self,
        _: &Probe,
        _: (),
        _: &mut CandidateWriter<'_, SketchSchema, ProbeBinding>,
    ) -> Result<(), Failure> {
        Ok(())
    }
}

impl OperationHandler<SketchSchema, UngrantedRelationBinding> for ElementHandler {
    fn decide(
        &self,
        input: &ProbeUngrantedRelation,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, UngrantedRelationBinding>,
    ) -> Result<(), Failure> {
        probe(reader, input.sketch, input.door, Asked::Owned)
    }
    fn build_candidate(
        &self,
        _: &ProbeUngrantedRelation,
        _: (),
        _: &mut CandidateWriter<'_, SketchSchema, UngrantedRelationBinding>,
    ) -> Result<(), Failure> {
        Ok(())
    }
}

impl OperationHandler<SketchSchema, UngrantedKeyBinding> for ElementHandler {
    fn decide(
        &self,
        input: &ProbeUngrantedKey,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, UngrantedKeyBinding>,
    ) -> Result<(), Failure> {
        probe(reader, input.sketch, input.door, Asked::Owned)
    }
    fn build_candidate(
        &self,
        _: &ProbeUngrantedKey,
        _: (),
        _: &mut CandidateWriter<'_, SketchSchema, UngrantedKeyBinding>,
    ) -> Result<(), Failure> {
        Ok(())
    }
}
