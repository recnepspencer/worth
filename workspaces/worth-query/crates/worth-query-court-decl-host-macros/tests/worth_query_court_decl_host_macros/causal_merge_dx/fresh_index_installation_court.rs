//! Managed decision reads are outside the fresh producer contract.
use super::frame_dependency::Frame;
use super::fresh_measure::FreshRemeasureOp;
use super::program::{MeasureConfig, PartHome};
use super::schema::*;
use std::cell::Cell;
use worth_query_decl::facade::{
    application_query::ApplicationManagedIndexDefinition, application_schema::*, WorthManagedIndex,
    WorthQuery, WorthQueryRelation, WorthQueryRow,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationContributionSetup, WorthQueryApplicationManagedIndexRegistration,
    },
    application_installation::ApplicationBuildIdentity,
    primary_graph::WorthQueryPrimaryGraphInstallationDenial,
    WorthQueryHomeConfig,
};

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Footprint, namespace = PARTS, member)]
pub struct IndexedFootprint {
    #[worth_query(field = FootprintRow::COL.label)]
    pub label: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = IndexedFootprint, public = true, root = Footprint, scope = PartRow::COL.id,
    root_path(forward(PartFootprint)), limits = 8,
)]
pub struct FootprintSource {
    #[worth_query(scope)]
    pub part: u64,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = PartSchema, record = Footprint, source = FootprintSourceBinding, probe = String,
    kind = text_prefix(IndexedFootprint::label()), namespace = "causal-merge.dx.footprint-index", version = 1,
)]
pub struct FootprintIndex;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    scope = PartRow::COL.id, public = true, managed_index = FootprintIndex, limits = 8,
)]
pub struct FindFootprint {
    #[worth_query(scope)]
    pub part: u64,
    #[worth_query(probe)]
    pub prefix: String,
}

#[derive(WorthQueryRelation)]
#[worth_query(from = Frame, to = Part, reference(PartSchema, Records))]
pub struct FramePeer;
impl OperationReads<FreshRemeasureOp> for FramePeer {}

#[derive(Clone, Copy)]
enum IndexRead {
    Own,
    SharedOwner,
}

thread_local! {
    static INDEX_READ: Cell<Option<IndexRead>> = const { Cell::new(None) };
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
    let Some(read) = INDEX_READ.get() else {
        return schema;
    };
    let schema = schema
        .query::<FootprintSourceQuery>()
        .managed_index(ApplicationManagedIndexDefinition::<
            PartSchema,
            FootprintIndex,
        >::new())
        .query::<FindFootprintQuery>();
    let operation = FreshRemeasureOp::reference();
    match read {
        IndexRead::Own => {
            schema.operation_managed_index_read::<FindFootprintBinding, _, _>(operation)
        }
        IndexRead::SharedOwner => schema
            .operation_shared_owner_managed_index_read::<FindFootprintBinding, _, _, _, _, _>(
                operation,
                FramePeer::reference(),
            ),
    }
}

pub(super) fn configure(
    setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if INDEX_READ.get().is_some() {
        FootprintIndex::install_managed_index(setup)?;
    }
    Ok(())
}

fn assert_refused(read: IndexRead) {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    INDEX_READ.set(Some(read));
    let config = WorthQueryHomeConfig::new(build, (MeasureConfig::default(),))
        .with_initial_state(|_, graph, installed| super::program::seed(graph, installed));
    let opened = PartHome::open_memory(config);
    INDEX_READ.set(None);
    let Err(denial) = opened else {
        panic!("fresh producer installed with a managed decision read");
    };
    let detail = format!("{denial:?}");
    assert!(
        detail.contains("ProducerBindingMeaningMismatch"),
        "{detail}"
    );
    assert!(
        detail.contains("causal-merge.dx.fresh-remeasure.v1"),
        "{detail}"
    );
}

#[test]
fn fresh_producer_installation_refuses_own_scope_index_reads() {
    assert_refused(IndexRead::Own);
}

#[test]
fn fresh_producer_installation_refuses_shared_owner_index_reads() {
    assert_refused(IndexRead::SharedOwner);
}
