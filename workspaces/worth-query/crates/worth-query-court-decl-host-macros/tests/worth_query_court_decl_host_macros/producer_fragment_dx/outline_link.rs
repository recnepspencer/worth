//! The outline's optional payload edge and the edits that depend on its weight.
pub(super) mod peer_reader;

use super::operation::{FirstOutlineBinding, LaterOutlineBinding, LaterOutlineOp};
use super::schema::*;
use super::{execution, Failure};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    WorthQuery, WorthQueryRecord, WorthQueryRelation, WorthQueryRow,
};
use worth_query_host::facade::primary_graph::*;

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Outline, to = Sketch, reference(SketchSchema, Records),
)]
pub struct OutlineLink;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OutlineLinkFacts)]
pub struct OutlineLinkRow {
    pub weight: u64,
}

type Weight = RelationFieldSelection<Records, Outline, OutlineLink, OutlineLinkFacts, u64>;
impl OperationWrites<LaterOutlineOp> for Weight {}

pub(super) fn weight() -> Weight {
    select_relation_field(Records, Outline, OutlineLink, OutlineLinkFacts, "Weight")
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Sketch, namespace = OUTLINES)]
pub struct LinkPayload {
    #[worth_query(relation_field = Weight)]
    pub weight: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Outline, namespace = OUTLINES, member)]
pub struct OutlineLinks {
    #[worth_query(relation = OutlineLink, nested = LinkPayload)]
    pub links: Vec<LinkPayload>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    result = OutlineLinks, public = true, root = Outline, scope = OutlineRow::COL.sketch, limits = 8,
)]
pub struct ReadOutlineLinks {
    #[worth_query(scope)]
    pub sketch: u64,
}

pub(super) const PEER: u64 = 2;
pub(super) const INITIAL_WEIGHT: u64 = 10;

#[derive(Clone, Copy)]
pub enum LinkEffect {
    Unlink,
    Increment,
}

type Edge = WorthQueryInvariantRelation<SketchSchema, OutlineLink, Outline, Sketch>;
type SketchTarget = WorthQueryInvariantMutationTarget<SketchSchema, Sketch>;

pub enum LinkEdit {
    Unlink(SketchTarget),
    Update(Edge, u64),
}

pub fn decide(
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, LaterOutlineBinding>,
    effect: LinkEffect,
    outline: &WorthQueryInvariantEntityIdentity<SketchSchema, Outline>,
) -> Result<LinkEdit, HandlerExecutionDenial> {
    let mut edges = reader
        .relations_from(OutlineLink::reference(), outline)
        .map_err(HandlerExecutionDenial::new)?;
    let edge = edges
        .pop()
        .expect("the first producer made the payload edge");
    let observed = reader
        .relation_field(&edge, weight())?
        .expect("initialized weight");
    match effect {
        LinkEffect::Unlink => reader
            .mutation_target(edge.to())
            .map(LinkEdit::Unlink)
            .map_err(HandlerExecutionDenial::new),
        LinkEffect::Increment => Ok(LinkEdit::Update(edge, observed + 1)),
    }
}

pub fn initialize(
    writer: &mut CandidateWriter<'_, SketchSchema, FirstOutlineBinding>,
    outline: &WorthQueryApplicationEffectEntity<SketchSchema, Outline>,
    sketch: &WorthQueryApplicationEffectEntity<SketchSchema, Sketch>,
) -> Result<(), Failure> {
    let link = writer
        .link_for_initialization(OutlineLink::reference(), "outline-link", outline, sketch)
        .map_err(execution)?;
    writer
        .initialize_relation_field(
            &link,
            weight(),
            ApplicationEncodedScalarValue::try_new(INITIAL_WEIGHT).map_err(execution)?,
        )
        .map_err(execution)
}

impl LinkEdit {
    pub fn apply(
        self,
        writer: &mut CandidateWriter<'_, SketchSchema, LaterOutlineBinding>,
        outline: &WorthQueryApplicationEffectEntity<SketchSchema, Outline>,
    ) -> Result<(), Failure> {
        match self {
            Self::Unlink(target) => {
                let sketch = writer.projected_entity(&target).map_err(execution)?;
                writer.unlink(OutlineLink::reference(), outline, &sketch)
            }
            Self::Update(edge, value) => writer.write_relation_field(
                &edge,
                weight(),
                ApplicationEncodedScalarValue::try_new(value).map_err(execution)?,
            ),
        }
        .map_err(execution)
    }
}
