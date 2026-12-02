//! The actions an owner runs on a panel: one changes the producers' source,
//! the other reads the panel's projected sides.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    worth_query_identity, worth_query_structured_value_binding, WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

use super::schema::*;
use super::{execution, Failure};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    input = ResizeInput, operation = ResizeOp, binding = ResizeBinding,
    delivery = PanelResized, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Panel>, program, principal_only,
    access(
        read_entities: [Panel];
        read_fields: [PanelRow::COL.id];
        reads_records: [PanelFacts];
        writes: [PanelRow::COL.width];
    )
)]
pub struct Resize {
    #[worth_query(scope = PanelRow::COL.id)]
    pub panel: u64,
    pub width: u64,
}

worth_query_structured_value_binding!(pub SidesBinding for Vec<String> {
    identity: worth_query_identity!(PANELS, body)
});

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    input = InspectInput, operation = InspectOp, binding = InspectBinding,
    delivery = PanelInspected, result = SidesBinding,
    decision = Vec<String>, program, principal_only,
    access(
        read_entities: [Panel];
        read_fields: [PanelRow::COL.id];
    )
)]
pub struct Inspect {
    #[worth_query(scope = PanelRow::COL.id)]
    pub panel: u64,
}
impl OperationReads<InspectOp> for PanelFaces {}

pub struct PanelHandler;

impl OperationHandler<PanelSchema, ResizeBinding> for PanelHandler {
    fn decide(
        &self,
        input: &Resize,
        reader: &mut DecisionReader<'_, '_, '_, PanelSchema, ResizeBinding>,
    ) -> Result<ObservedTarget<Panel>, Failure> {
        let id = PanelRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let panel = view.resolve(id, input.panel).map_err(execution)?;
        view.read(&panel, PanelFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&panel).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &Resize,
        panel: ObservedTarget<Panel>,
        writer: &mut CandidateWriter<'_, PanelSchema, ResizeBinding>,
    ) -> Result<(), Failure> {
        let edit = PanelWidth {
            width: FieldEdit::Set(input.width),
        }
        .into_edit()
        .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        let panel = view.target(&panel).map_err(execution)?;
        view.apply_edit(&panel, PanelFacts, edit).map_err(execution)
    }
}

impl OperationHandler<PanelSchema, InspectBinding> for PanelHandler {
    fn decide(
        &self,
        input: &Inspect,
        reader: &mut DecisionReader<'_, '_, '_, PanelSchema, InspectBinding>,
    ) -> Result<Vec<String>, Failure> {
        let panel = reader
            .resolve_entity(PanelRow::COL.id, input.panel)
            .map_err(execution)?;
        let carrier = reader.entity_member(&panel).map_err(execution)?;
        let faces = reader
            .derived_member_relations_from(PanelFaces::reference(), &carrier)
            .map_err(execution)?;
        Ok(faces
            .iter()
            .filter_map(|face| face.to().case().map(str::to_owned))
            .collect())
    }
    fn build_candidate(
        &self,
        _: &Inspect,
        sides: Vec<String>,
        _: &mut CandidateWriter<'_, PanelSchema, InspectBinding>,
    ) -> Result<Vec<String>, Failure> {
        Ok(sides)
    }
}

/// The column an action's access block writes is its compile-time write
/// capability: `Resize` declares `writes: [PanelRow::COL.width]` and no
/// separate `writes(..)` list, yet the typed write bound holds.
#[test]
fn a_nominal_access_write_is_the_actions_typed_write_capability() {
    fn writable<Selection: RecordSelection>(_: Selection)
    where
        Selection::WriteMarker: OperationWrites<ResizeOp>,
    {
    }
    writable(PanelRow::COL.width);
}
