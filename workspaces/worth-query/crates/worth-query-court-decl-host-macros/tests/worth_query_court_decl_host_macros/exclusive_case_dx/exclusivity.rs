//! Actions exercising one-of exclusivity and repeated atomic replacement.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, UnitApplicationValueBinding},
    WorthQueryAction, WorthQueryEdit,
};
use worth_query_host::facade::primary_graph::{
    CandidateEntity, CandidateWriter, DecisionReader, FragmentDenial, ObservedTarget,
    OperationHandler, View, Writing,
};

use super::schema::*;
use super::{execution, Failure};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum RawSiblingWrite {
    Free,
    Length,
    Angle,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum ConflictMode {
    WriteOneOfThenRawWrite,
    RawSiblingWriteOnly,
    WriteOneOfThenSiblingEdit,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = StageCreatedConflictInput, operation = StageCreatedConflictOp,
    binding = StageCreatedConflictBinding, delivery = CreatedConflictStaged,
    result = UnitApplicationValueBinding, decision = (), program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        creates: [Dimension];
        writes_records: [DimensionFacts];
        reads_one_of: [KindCases];
        writes_one_of: [KindCases];
    )
)]
pub struct StageCreatedConflict {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub anchor: u64,
    pub new_id: u64,
    pub first: Kind,
    pub second: RawSiblingWrite,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = StageExistingConflictInput, operation = StageExistingConflictOp,
    binding = StageExistingConflictBinding, delivery = ExistingConflictStaged,
    result = UnitApplicationValueBinding, decision = ObservedTarget<Dimension>,
    program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        reads_one_of: [KindCases];
        writes_one_of: [KindCases];
    )
)]
pub struct StageExistingConflict {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub mode: ConflictMode,
    pub first: Kind,
    pub second: RawSiblingWrite,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = ReplaceCaseTwiceInput, operation = ReplaceCaseTwiceOp,
    binding = ReplaceCaseTwiceBinding, delivery = CaseReplacedTwice,
    result = UnitApplicationValueBinding, decision = Option<ObservedTarget<Dimension>>,
    program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        creates: [Dimension];
        writes_records: [DimensionFacts];
        reads_one_of: [KindCases];
        writes_one_of: [KindCases];
    )
)]
pub struct ReplaceCaseTwice {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub create_id: Option<u64>,
    pub first: Kind,
    pub second: Kind,
}

#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Dimension, aspect = kind_cases::LengthAspect)]
struct LengthValuePatch {
    #[worth_query(column = kind_cases::LengthRow::COL.value)]
    value: FieldEdit<u64>,
}

pub struct ExclusivityHandler;

fn write_raw_case(
    view: &mut View<'_, Records, Writing<'_>>,
    target: &CandidateEntity<Dimension>,
    case: RawSiblingWrite,
) -> Result<(), FragmentDenial> {
    let mut work = |_, _| Ok(());
    match case {
        RawSiblingWrite::Free => view.write(
            target,
            kind_cases::FreeAspect,
            &kind_cases::FreeRow {},
            &mut work,
        ),
        RawSiblingWrite::Length => view.write(
            target,
            kind_cases::LengthAspect,
            &kind_cases::LengthRow {
                value: 77,
                label: "raw".to_owned(),
            },
            &mut work,
        ),
        RawSiblingWrite::Angle => view.write(
            target,
            kind_cases::AngleAspect,
            &kind_cases::AngleRow { degrees: 45 },
            &mut work,
        ),
    }
}

impl OperationHandler<SketchSchema, StageCreatedConflictBinding> for ExclusivityHandler {
    fn decide(
        &self,
        input: &StageCreatedConflict,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, StageCreatedConflictBinding>,
    ) -> Result<(), Failure> {
        let id = DimensionRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let _ = view.resolve(id, input.anchor).map_err(execution)?;
        Ok(())
    }

    fn build_candidate(
        &self,
        input: &StageCreatedConflict,
        _: (),
        writer: &mut CandidateWriter<'_, SketchSchema, StageCreatedConflictBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let key = format!("dimension-conflict-{}", input.new_id);
        let dim = view.create(Dimension, &key).map_err(execution)?;
        let mut work = |_, _| Ok(());
        view.write(
            &dim,
            DimensionFacts,
            &DimensionRow { id: input.new_id },
            &mut work,
        )
        .map_err(execution)?;
        view.write_one_of(&dim, &input.first, &mut work)
            .map_err(execution)?;
        write_raw_case(&mut view, &dim, input.second).map_err(execution)
    }
}

impl OperationHandler<SketchSchema, StageExistingConflictBinding> for ExclusivityHandler {
    fn decide(
        &self,
        input: &StageExistingConflict,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, StageExistingConflictBinding>,
    ) -> Result<ObservedTarget<Dimension>, Failure> {
        let id = DimensionRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let dim = view.resolve(id, input.dimension).map_err(execution)?;
        view.read(&dim, KindCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&dim).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &StageExistingConflict,
        decision: ObservedTarget<Dimension>,
        writer: &mut CandidateWriter<'_, SketchSchema, StageExistingConflictBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let dim = view.target(&decision).map_err(execution)?;
        let mut work = |_, _| Ok(());
        match input.mode {
            ConflictMode::WriteOneOfThenRawWrite => {
                view.write_one_of(&dim, &input.first, &mut work)
                    .map_err(execution)?;
                write_raw_case(&mut view, &dim, input.second).map_err(execution)
            }
            ConflictMode::RawSiblingWriteOnly => {
                write_raw_case(&mut view, &dim, input.second).map_err(execution)
            }
            ConflictMode::WriteOneOfThenSiblingEdit => {
                view.write_one_of(&dim, &input.first, &mut work)
                    .map_err(execution)?;
                let edit = (LengthValuePatch {
                    value: FieldEdit::Set(99),
                })
                .into_edit()
                .map_err(execution)?;
                view.apply_edit(&dim, kind_cases::LengthAspect, edit)
                    .map_err(execution)
            }
        }
    }
}

impl OperationHandler<SketchSchema, ReplaceCaseTwiceBinding> for ExclusivityHandler {
    fn decide(
        &self,
        input: &ReplaceCaseTwice,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, ReplaceCaseTwiceBinding>,
    ) -> Result<Option<ObservedTarget<Dimension>>, Failure> {
        let id = DimensionRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let dim = view.resolve(id, input.dimension).map_err(execution)?;
        if input.create_id.is_some() {
            return Ok(None);
        }
        view.read(&dim, KindCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&dim).map(Some).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &ReplaceCaseTwice,
        decision: Option<ObservedTarget<Dimension>>,
        writer: &mut CandidateWriter<'_, SketchSchema, ReplaceCaseTwiceBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let mut work = |_, _| Ok(());
        let dim = match (decision, input.create_id) {
            (Some(target), None) => view.target(&target).map_err(execution)?,
            (None, Some(new_id)) => {
                let key = format!("dimension-replaced-{new_id}");
                let dim = view.create(Dimension, &key).map_err(execution)?;
                view.write(
                    &dim,
                    DimensionFacts,
                    &DimensionRow { id: new_id },
                    &mut work,
                )
                .map_err(execution)?;
                dim
            }
            _ => unreachable!("decision matches create_id"),
        };
        view.write_one_of(&dim, &input.first, &mut work)
            .map_err(execution)?;
        view.write_one_of(&dim, &input.second, &mut work)
            .map_err(execution)
    }
}
