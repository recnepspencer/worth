//! A real merge probes authored candidate boxes or the target parent's output boxes.
pub(super) mod incremental;
pub(super) mod index;
mod trace;
use self::index::*;
use super::fresh_measure::{
    FreshMeasurer, FreshRemeasure, FreshRemeasureBinding, FreshRemeasureOp, FreshlyKeptFootprint,
};
use super::measure::FootprintFamily;
use super::program::{MeasureConfig, PartHome};
use super::schema::*;
use super::*;
use std::cell::{Cell, RefCell};
use worth_query_decl::facade::{
    application_query::ApplicationManagedIndexDefinition, application_schema::*, WorthQueryProducer,
};
use worth_query_host::facade::{
    application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    branches::{MergeOutcome, PreviewOutcome},
    primary_graph::{
        DecisionReader, WorthQueryApplicationEntityKey, WorthQueryApplicationRelationSeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
    WorthQueryHomeConfig,
};

#[derive(Clone, Copy)]
enum Mode {
    Authored,
    Previous,
    Derived,
    Incremental,
}

thread_local! {
    static MODE: Cell<Option<Mode>> = const { Cell::new(None) };
    static PROBE_POSITION: Cell<f64> = const { Cell::new(12.0) };
    static HITS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

struct Probing;
impl Probing {
    fn begin(mode: Mode) -> Self {
        MODE.set(Some(mode));
        PROBE_POSITION.set(12.0);
        HITS.with_borrow_mut(Vec::clear);
        Self
    }
}
impl Drop for Probing {
    fn drop(&mut self) {
        MODE.set(None);
    }
}

pub(super) fn seed_membership(
    graph: &mut WorthQueryPrimaryGraphBootstrap<PartSchema>,
    id: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if matches!(MODE.get(), Some(Mode::Authored | Mode::Incremental)) {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ItemMembership::reference(),
            format!("item-membership-{id}"),
            WorthQueryApplicationEntityKey::new(format!("part-{id}")).unwrap(),
            WorthQueryApplicationEntityKey::new(format!("part-{id}")).unwrap(),
        ))?;
    }
    Ok(())
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
    let operation = FreshRemeasureOp::reference();
    match MODE.get() {
        Some(Mode::Authored) => schema
            .query::<ItemSourceQuery>()
            .managed_index(ApplicationManagedIndexDefinition::<PartSchema, ItemBoxes>::new())
            .query::<FindItemsQuery>()
            .operation_managed_index_read::<FindItemsBinding, _, _>(operation),
        Some(Mode::Previous | Mode::Derived) => schema
            .query::<OutputBoxSourceQuery>()
            .managed_index(ApplicationManagedIndexDefinition::<PartSchema, OutputBoxes>::new())
            .query::<FindOutputBoxesQuery>()
            .operation_managed_index_read::<FindOutputBoxesBinding, _, _>(operation),
        Some(Mode::Incremental) => incremental::declare(schema),
        None => schema,
    }
}

macro_rules! spatial_producer {
    ($name:ident, $read:ident($binding:ty), $identity:literal) => {
        #[derive(WorthQueryProducer)]
        #[worth_query(
            schema = PartSchema, identity = $identity, operation = FreshRemeasureBinding,
            family = FootprintFamily, provider = FreshMeasurer, role = FreshlyKeptFootprint,
            reuse = "exact-source",
            applicability = &[WorthQueryProducerApplicability::new(
                FootprintFamily::IDENTITY, WorthQueryProducerLifecyclePosture::Preserve,
            )],
            ownership = ProducerPublicationOwnership::SourceScopeCascade,
            fresh_evaluation = true, merge_only = true, $read($binding),
            settled_upstream_families = &[FootprintFamily::IDENTITY, super::settled_gauge::GaugeFamily::IDENTITY],
        )]
        pub struct $name;

        impl WorthQueryApplicationProducerProvider<PartSchema, $name> for FreshMeasurer {
            type DenialValue = WorthQueryUndeclaredProducerDenial;
            const SEMANTIC_IDENTITY: &'static str = $identity;
            fn operation_input(&self, item: &PartView) -> FreshRemeasure {
                FreshRemeasure { part: item.id, area: item.area() }
            }
            fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
                super::measure::publication_key(identity)
            }
        }
    };
}

spatial_producer!(
    FreshSpatialProducer,
    authored_source_managed_index_reads(FindItemsBinding),
    "causal-merge.dx.fresh-spatial"
);
spatial_producer!(
    MergeSpatialProducer,
    settled_parent_basis_index_reads(FindOutputBoxesBinding),
    "causal-merge.dx.merge-spatial"
);
spatial_producer!(
    DerivedSpatialProducer,
    authored_source_managed_index_reads(FindOutputBoxesBinding),
    "causal-merge.dx.derived-spatial"
);

pub(super) fn declare_producer(
    contracts: &mut WorthQueryApplicationContributionContracts<PartSchema>,
) -> Result<bool, WorthQueryPrimaryGraphInstallationDenial> {
    match MODE.get() {
        Some(Mode::Authored) => {
            contracts.producer::<FreshSpatialProducer>()?;
            contracts.conditional::<WorthQueryProducerReadiness<
                super::footprint_feature::FootprintFeature,
                FreshSpatialProducer,
            >>()?;
        }
        Some(Mode::Previous) => {
            contracts.producer::<MergeSpatialProducer>()?;
            contracts.conditional::<WorthQueryProducerReadiness<
                super::footprint_feature::FootprintFeature,
                MergeSpatialProducer,
            >>()?;
        }
        Some(Mode::Derived) => {
            contracts.producer::<DerivedSpatialProducer>()?;
            contracts.conditional::<WorthQueryProducerReadiness<
                super::footprint_feature::FootprintFeature,
                DerivedSpatialProducer,
            >>()?;
        }
        Some(Mode::Incremental) | None => return Ok(false),
    }
    Ok(true)
}

pub(super) fn install_producer(
    setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
    producer: &FreshMeasurer,
) -> Result<bool, WorthQueryPrimaryGraphInstallationDenial> {
    match MODE.get() {
        Some(Mode::Authored) => {
            index::install_items(setup)?;
            setup.producer::<FreshSpatialProducer>(producer.clone())?;
            setup.conditional::<WorthQueryProducerReadiness<
                super::footprint_feature::FootprintFeature,
                FreshSpatialProducer,
            >>(())?;
        }
        Some(Mode::Previous) => {
            index::install_outputs(setup)?;
            setup.producer::<MergeSpatialProducer>(producer.clone())?;
            setup.conditional::<WorthQueryProducerReadiness<
                super::footprint_feature::FootprintFeature,
                MergeSpatialProducer,
            >>(())?;
        }
        Some(Mode::Derived) => {
            index::install_outputs(setup)?;
            setup.producer::<DerivedSpatialProducer>(producer.clone())?;
            setup.conditional::<WorthQueryProducerReadiness<
                super::footprint_feature::FootprintFeature,
                DerivedSpatialProducer,
            >>(())?;
        }
        Some(Mode::Incremental) | None => return Ok(false),
    }
    Ok(true)
}

pub(super) fn probe(
    item: u64,
    reader: &mut DecisionReader<'_, '_, '_, PartSchema, FreshRemeasureBinding>,
) -> Result<Option<u64>, Failure> {
    let hits: Vec<u64> = match MODE.get() {
        Some(Mode::Authored) => reader
            .index_query_entities::<FindItemsBinding>(FindItems {
                item,
                region: around(7.0),
            })
            .map_err(execution)?
            .into_iter()
            .map(|(_, row)| row.position)
            .collect(),
        Some(Mode::Previous) => reader
            .index_query_entities::<FindOutputBoxesBinding>(FindOutputBoxes {
                item,
                region: around(PROBE_POSITION.get()),
            })
            .map_err(execution)?
            .into_iter()
            .map(|(_, row)| row.position)
            .collect(),
        _ => return Ok(None),
    };
    let prior_area = matches!(MODE.get(), Some(Mode::Previous))
        .then(|| *hits.first().expect("the target has one committed box"));
    HITS.with_borrow_mut(|observed| *observed = hits);
    Ok(prior_area)
}

#[test]
fn fresh_settlement_finds_an_authored_row_that_moves_into_the_probe() {
    settles_with_expected_hits(Mode::Authored, 7);
}

#[test]
fn two_parent_settlement_reads_the_targets_committed_output_boxes() {
    settles_with_expected_hits(Mode::Previous, 12);
}

fn settles_with_expected_hits(mode: Mode, expected: u64) {
    let _probe = Probing::begin(mode);
    let workshop = Workshop::open(None);
    let session = workshop.session();
    // Warm the actual maintained index before diverging either branch.
    if matches!(mode, Mode::Authored) {
        session
            .ensure_index_ready(FindItems {
                item: 2,
                region: around(7.0),
            })
            .unwrap();
        assert!(session
            .query(FindItems {
                item: 2,
                region: around(7.0)
            })
            .unwrap()
            .is_empty());
    }
    let side = super::atomic_merge_court::diverged(&workshop, &session);
    if matches!(mode, Mode::Previous) {
        session
            .ensure_index_ready(FindOutputBoxes {
                item: 2,
                region: around(12.0),
            })
            .unwrap();
    }
    let branches = session.branches();
    let main = session.branch();
    let checkpoint = branches
        .open_change_stream(main, None)
        .unwrap()
        .checkpoint();
    let basis = if matches!(mode, Mode::Authored) {
        "authored"
    } else {
        "parent"
    };
    let trace = trace::Trace::start(&session, &session.clone().on_branch(side), basis, expected);
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
        panic!("disjoint changes can merge");
    };
    let outcome = branches
        .merge(main, side, preview.review().unwrap())
        .unwrap();
    assert!(
        matches!(outcome, MergeOutcome::Merged { .. }),
        "{outcome:?}"
    );
    HITS.with_borrow(|hits| assert_eq!(hits, &[expected]));
    super::atomic_merge_court::assert_target(&session, 7);
    if let Some(trace) = trace {
        let commits = branches
            .open_change_stream(main, Some(&checkpoint))
            .unwrap()
            .commits()
            .len();
        trace.finish(basis, &session, commits);
    }
}

#[test]
fn declaring_a_generated_box_index_as_authored_refuses_home_open() {
    let _probe = Probing::begin(Mode::Derived);
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    let config = WorthQueryHomeConfig::new(build, (MeasureConfig::default(),))
        .with_initial_state(|_, graph, installed| super::program::seed(graph, installed));
    let Err(denial) = PartHome::open_memory(config) else {
        panic!("a generated index cannot be an authored input");
    };
    let detail = format!("{denial:?}");
    assert!(
        detail.contains("ProducerBindingMeaningMismatch"),
        "{detail}"
    );
    assert!(
        detail.contains("causal-merge.dx.derived-spatial"),
        "{detail}"
    );
}

#[test]
fn a_late_rule_refusal_keeps_the_parent_index_and_head() {
    use super::sizing::{Deepen, Widen};
    use worth_query_host::facade::branches::BranchName;

    let _probe = Probing::begin(Mode::Previous);
    PROBE_POSITION.set(60.0);
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_with_config(
        None,
        &clock,
        MeasureConfig {
            publish_outcome: true,
            ..MeasureConfig::default()
        },
    );
    let workshop = Workshop { home, clock };
    let session = workshop.session();
    measure(&workshop, &session, 2);
    let branches = session.branches();
    let main = session.branch();
    let parent = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), parent)
        .unwrap()
        .branch();
    session.run(Widen { part: 2, width: 20 }).unwrap();
    measure(&workshop, &session, 2);
    session
        .clone()
        .on_branch(side)
        .run(Deepen { part: 2, depth: 10 })
        .unwrap();
    let find = || FindOutputBoxes {
        item: 2,
        region: around(60.0),
    };
    session.ensure_index_ready(find()).unwrap();
    let head = branches.observe(main).unwrap().revision();
    let checkpoint = branches
        .open_change_stream(main, None)
        .unwrap()
        .checkpoint();
    let trace = trace::Trace::start(&session, &session.clone().on_branch(side), "parent", 60);
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
        panic!("disjoint changes can merge");
    };
    let result = branches.merge(main, side, preview.review().unwrap());
    assert!(
        matches!(result, Ok(MergeOutcome::Conflicted(_))),
        "{result:?}"
    );
    HITS.with_borrow(|hits| assert_eq!(hits, &[60]));
    assert_eq!(branches.observe(main).unwrap().revision(), head);
    assert_eq!(session.query(find()).unwrap()[0].position, 60);
    assert_eq!(footprint(&session, 2), Some(60));
    assert_eq!(part(&session, 2).depth, 3);
    if let Some(trace) = trace {
        let commits = branches
            .open_change_stream(main, Some(&checkpoint))
            .unwrap()
            .commits()
            .len();
        trace.finish("refusal", &session, commits);
    }
}
