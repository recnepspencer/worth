//! The action that changes the producers' source.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    WorthQueryAction,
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
