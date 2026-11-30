//! The operations the two producers publish through, and their output roles.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

use super::schema::*;
use super::{execution, Failure};

pub type Target<E> = WorthQueryInvariantMutationTarget<PanelSchema, E>;

// Neither operation belongs to a program action, so each states its own
// principal-only mode and the contribution installs it.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    input = FirstCutInput, operation = FirstCutOp, binding = FirstCutBinding,
    result = UnitApplicationValueBinding, decision = Target<Panel>,
    outputs = FirstCutOutputs, require_from_query = ReadPanelQuery,
    access(
        read_entities: [Panel, Sheet];
        read_fields: [PanelRow::COL.id, PanelRow::COL.width];
        creates: [Sheet];
        links: [PanelSheet];
        writes_records: [SheetFacts];
    )
)]
pub struct FirstCut {
    #[worth_query(scope = PanelRow::COL.id)]
    pub panel: u64,
    pub width: u64,
}
impl ApplicationOperationAuthorization<PanelSchema> for FirstCutOp {
    type Mode = PrincipalOnly;
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    input = RecutInput, operation = RecutOp, binding = RecutBinding,
    result = UnitApplicationValueBinding, decision = Target<Sheet>,
    outputs = RecutOutputs, require_from_query = ReadPanelQuery,
    access(
        read_entities: [Panel, Sheet];
        read_fields: [PanelRow::COL.id, PanelRow::COL.width];
        reads_records: [SheetFacts];
        writes: [SheetRow::COL.area, SheetRow::COL.perimeter];
    )
)]
pub struct Recut {
    #[worth_query(scope = PanelRow::COL.id)]
    pub panel: u64,
    pub width: u64,
}
impl ApplicationOperationAuthorization<PanelSchema> for RecutOp {
    type Mode = PrincipalOnly;
}

pub struct FirstCutOutputs;
pub struct CreatedSheet;
impl WorthQueryApplicationOutputRole for CreatedSheet {
    type Schema = PanelSchema;
    type Contract = FirstCutOutputs;
    type Entity = Sheet;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "sheet";
}
impl ApplicationMutationOutputContract<PanelSchema> for FirstCutOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<CreatedSheet as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

pub struct RecutOutputs;
pub struct KeptSheet;
impl WorthQueryApplicationOutputRole for KeptSheet {
    type Schema = PanelSchema;
    type Contract = RecutOutputs;
    type Entity = Sheet;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "sheet";
}
impl ApplicationMutationOutputContract<PanelSchema> for RecutOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<KeptSheet as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

#[derive(Clone)]
pub struct Cutter;

const RELATIONAL: Option<&[WorthQueryOperationDurableCapability]> =
    Some(&[WorthQueryOperationDurableCapability::RelationalMutation]);

impl OperationHandler<PanelSchema, FirstCutBinding> for Cutter {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        input: &FirstCut,
        reader: &mut DecisionReader<'_, '_, '_, PanelSchema, FirstCutBinding>,
    ) -> Result<Target<Panel>, Failure> {
        let panel = reader
            .resolve_entity(PanelRow::COL.id, input.panel)
            .map_err(execution)?;
        reader.mutation_target(&panel).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &FirstCut,
        panel: Target<Panel>,
        writer: &mut CandidateWriter<'_, PanelSchema, FirstCutBinding>,
    ) -> Result<(), Failure> {
        let panel = writer.projected_entity(&panel).map_err(execution)?;
        let key = WorthQueryApplicationEntityKey::new(format!("sheet-{}", input.panel))
            .map_err(execution)?;
        let sheet = writer
            .create_entity_in_context(&panel, Sheet::reference(), key)
            .map_err(execution)?;
        let row = SheetRow {
            panel: input.panel,
            area: input.width * input.width,
            perimeter: 4 * input.width,
        };
        let (carrier, created) = (panel.for_fragment(), sheet.for_fragment());
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(&created, SheetFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.link(&carrier, PanelSheet, &created)
            .map_err(execution)?;
        writer
            .create_output::<CreatedSheet>(&sheet)
            .map_err(execution)
    }
}

impl OperationHandler<PanelSchema, RecutBinding> for Cutter {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        _: &Recut,
        reader: &mut DecisionReader<'_, '_, '_, PanelSchema, RecutBinding>,
    ) -> Result<Target<Sheet>, Failure> {
        let recut = reader
            .prior_output_if_present::<RecutBinding, KeptSheet>()
            .map_err(execution)?;
        let sheet = match recut {
            Some(sheet) => sheet,
            None => reader
                .prior_output::<FirstCutBinding, CreatedSheet>()
                .map_err(execution)?,
        };
        let observed = sheet.for_fragment();
        let mut view = reader.fragment(Records).map_err(execution)?;
        view.read(&observed, SheetFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        reader.mutation_target(&sheet).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &Recut,
        sheet: Target<Sheet>,
        writer: &mut CandidateWriter<'_, PanelSchema, RecutBinding>,
    ) -> Result<(), Failure> {
        let sheet = writer.projected_entity(&sheet).map_err(execution)?;
        let edit = SheetCut {
            area: FieldEdit::Set(input.width * input.width),
            perimeter: FieldEdit::Set(4 * input.width),
        }
        .into_edit()
        .map_err(execution)?;
        let kept = sheet.for_fragment();
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.apply_edit(&kept, SheetFacts, edit)
            .map_err(execution)?;
        writer
            .preserve_output::<KeptSheet>(&sheet)
            .map_err(execution)
    }
}
