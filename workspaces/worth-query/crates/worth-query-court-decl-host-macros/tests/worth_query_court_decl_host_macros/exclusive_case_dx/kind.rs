//! The actions that replace or edit a dimension's exclusive kind. They differ
//! only in the change they make and the access their operation installs.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    worth_query_identity, worth_query_structured_value_binding, WorthQueryAction, WorthQueryEdit,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedTarget, OperationHandler,
};

use super::schema::*;
use super::{execution, Failure};

/// Replaces the whole kind, through the access `writes_one_of` installs.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = SetKindInput, operation = SetKindOp, binding = SetKindBinding,
    delivery = KindSet, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Dimension>, program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        reads_one_of: [KindCases];
        writes_one_of: [KindCases];
    )
)]
pub struct SetKind {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub kind: Kind,
}

/// The same replacement over an operation that may write every case's columns
/// but may not remove one inactive sibling.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = SiblingKeptInput, operation = SiblingKeptOp, binding = SiblingKeptBinding,
    delivery = SiblingKept, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Dimension>, program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        reads_one_of: [KindCases];
        writes: [
            kind_cases::LengthRow::COL.value,
            kind_cases::LengthRow::COL.label,
            kind_cases::AngleRow::COL.degrees,
        ];
        removes: [kind_cases::FreeAspect];
    )
)]
pub struct SetKindKeepingAngle {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub kind: Kind,
}

#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Dimension, aspect = kind_cases::LengthAspect)]
struct LengthPatch {
    #[worth_query(column = kind_cases::LengthRow::COL.value)]
    value: FieldEdit<u64>,
}

/// Edits one column of the length case without replacing the kind.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = EditLengthInput, operation = EditLengthOp, binding = EditLengthBinding,
    delivery = LengthEdited, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Dimension>, program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        reads_one_of: [KindCases];
        writes: [kind_cases::LengthRow::COL.value];
    )
)]
pub struct EditLength {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub value: u64,
}

worth_query_structured_value_binding!(pub KindBinding for Kind {
    identity: worth_query_identity!(SKETCH, body)
});

/// Reads the whole kind through the decision's fragment view.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = InspectKindInput, operation = InspectKindOp, binding = InspectKindBinding,
    delivery = KindInspected, result = KindBinding,
    decision = Kind, program, principal_only,
    access(
        read_entities: [Dimension];
        read_fields: [DimensionRow::COL.id];
        reads_one_of: [KindCases];
    )
)]
pub struct InspectKind {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
}

pub struct KindHandler;

impl OperationHandler<SketchSchema, InspectKindBinding> for KindHandler {
    fn decide(
        &self,
        input: &InspectKind,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, InspectKindBinding>,
    ) -> Result<Kind, Failure> {
        let id = DimensionRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let dimension = view.resolve(id, input.dimension).map_err(execution)?;
        view.read(&dimension, KindCases, &mut |_, _| Ok(()))
            .map_err(execution)
    }

    fn build_candidate(
        &self,
        _: &InspectKind,
        kind: Kind,
        _: &mut CandidateWriter<'_, SketchSchema, InspectKindBinding>,
    ) -> Result<Kind, Failure> {
        Ok(kind)
    }
}

macro_rules! kind_handler {
    ($action:ty, $binding:ty, |$input:ident, $view:ident, $target:ident| $change:expr) => {
        impl OperationHandler<SketchSchema, $binding> for KindHandler {
            fn decide(
                &self,
                input: &$action,
                reader: &mut DecisionReader<'_, '_, '_, SketchSchema, $binding>,
            ) -> Result<ObservedTarget<Dimension>, Failure> {
                let id = DimensionRow::COL.id.checked().map_err(execution)?;
                let mut view = reader.fragment(Records).map_err(execution)?;
                let dimension = view.resolve(id, input.dimension).map_err(execution)?;
                view.read(&dimension, KindCases, &mut |_, _| Ok(()))
                    .map_err(execution)?;
                view.target(&dimension).map_err(execution)
            }

            fn build_candidate(
                &self,
                $input: &$action,
                decision: ObservedTarget<Dimension>,
                writer: &mut CandidateWriter<'_, SketchSchema, $binding>,
            ) -> Result<(), Failure> {
                let mut $view = writer.fragment(Records).map_err(execution)?;
                let $target = $view.target(&decision).map_err(execution)?;
                $change.map_err(execution)
            }
        }
    };
}

kind_handler!(SetKind, SetKindBinding, |input, view, target| view
    .write_one_of(&target, &input.kind, &mut |_, _| Ok(())));
kind_handler!(
    SetKindKeepingAngle,
    SiblingKeptBinding,
    |input, view, target| view.write_one_of(&target, &input.kind, &mut |_, _| Ok(()))
);
kind_handler!(EditLength, EditLengthBinding, |input, view, target| {
    let patch = LengthPatch {
        value: FieldEdit::Set(input.value),
    };
    let edit = patch.into_edit().map_err(execution)?;
    view.apply_edit(&target, kind_cases::LengthAspect, edit)
});
