//! A coupled edit reconciles output using the last committed box.
use super::super::{
    footprint_feature::FootprintFeature,
    measure::{
        FirstMeasureProducer, KeptFootprint, Measurer, Remeasure, RemeasureBinding, RemeasureOp,
    },
    program::FootprintGraph,
    sizing::WidenAndMeasure,
};
use super::*;
use worth_query_decl::facade::application_query::ApplicationManagedIndexBinding;
use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;

const IDENTITY: &str = "causal-merge.dx.incremental-spatial";

#[derive(WorthQueryProducer)]
#[worth_query(
    schema = PartSchema, identity = IDENTITY, operation = RemeasureBinding,
    family = FootprintFamily, provider = Measurer, role = KeptFootprint, reuse = "exact-source",
    applicability = &[WorthQueryProducerApplicability::new(
        FootprintFamily::IDENTITY, WorthQueryProducerLifecyclePosture::Preserve,
    )],
    ownership = ProducerPublicationOwnership::SourceScopeCascade,
    fresh_evaluation = false,
    prior_committed_output_index_reads(FindOutputBoxesBinding),
)]
pub struct IncrementalSpatialProducer;

impl WorthQueryApplicationProducerProvider<PartSchema, IncrementalSpatialProducer> for Measurer {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = IDENTITY;
    fn operation_input(&self, item: &PartView) -> Remeasure {
        Remeasure {
            part: item.id,
            area: item.area(),
        }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        super::super::measure::publication_key(identity)
    }
}

pub(in super::super) type RequiredPair = WorthQueryRequiredFeaturePair<
    PartSchema,
    FootprintFeature,
    FirstMeasureProducer,
    WorthQueryProducerReadiness<FootprintFeature, FirstMeasureProducer>,
    IncrementalSpatialProducer,
    WorthQueryProducerReadiness<FootprintFeature, IncrementalSpatialProducer>,
>;

pub(in super::super) fn active() -> bool {
    matches!(MODE.get(), Some(Mode::Incremental))
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
    schema
        .query::<ItemSourceQuery>()
        .managed_index(ApplicationManagedIndexDefinition::<PartSchema, ItemBoxes>::new())
        .query::<FindItemsQuery>()
        .query::<OutputBoxSourceQuery>()
        .managed_index(ApplicationManagedIndexDefinition::<PartSchema, OutputBoxes>::new())
        .query::<FindOutputBoxesQuery>()
        .operation_managed_index_read::<FindOutputBoxesBinding, _, _>(RemeasureOp::reference())
}

pub(in super::super) fn probe(
    item: u64,
    reader: &mut DecisionReader<'_, '_, '_, PartSchema, RemeasureBinding>,
) -> Result<(), Failure> {
    if active() {
        let hits = reader
            .index_query_entities::<FindOutputBoxesBinding>(FindOutputBoxes {
                item,
                region: around(PROBE_POSITION.get()),
            })
            .map_err(execution)?;
        HITS.with_borrow_mut(|observed| {
            *observed = hits.into_iter().map(|(_, row)| row.position).collect()
        });
    }
    Ok(())
}

#[test]
fn coupled_producer_reads_its_committed_box_before_replacing_it() {
    let _probe = Probing::begin(Mode::Incremental);
    PROBE_POSITION.set(6.0);
    let workshop = Workshop::open(None);
    let session = workshop.session();
    assert_eq!(measure(&workshop, &session, 2), 1);
    session
        .ensure_index_ready(FindOutputBoxes {
            item: 2,
            region: around(6.0),
        })
        .unwrap();
    session
        .ensure_index_ready(FindItems {
            item: 2,
            region: around(3.0),
        })
        .unwrap();
    DELTAS.with_borrow_mut(Vec::clear);
    WATCH_DELTA.set(true);
    let outcome = session
        .batch()
        .ordered()
        .run(1_u64, |draft| {
            draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part: 2, width: 4 });
            Ok::<(), std::convert::Infallible>(())
        })
        .map(Result::unwrap)
        .unwrap();
    assert!(matches!(
        outcome,
        WorthQueryEditEnvelopeOutcome::Committed(_)
    ));
    HITS.with_borrow(|hits| assert_eq!(hits, &[6]));
    assert_eq!(footprint(&session, 2), Some(12));
    DELTAS.with_borrow(|all| assert!(all.contains(&(1, 1)), "{all:?}"));
}

use worth_query_host::facade::application_invariants::{
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantManagedIndexBinding,
    WorthQueryApplicationInvariantSchemaResolver, WorthQueryApplicationInvariantScopePlanner,
};

thread_local! {
    static WATCH_DELTA: Cell<bool> = const { Cell::new(false) };
    static DELTAS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

pub(in super::super) struct AuthoredDelta {
    item: WorthQueryApplicationInvariantEntityBinding<PartSchema, Part>,
    index: WorthQueryApplicationInvariantManagedIndexBinding<PartSchema, ItemBoxes>,
}

impl AuthoredDelta {
    pub(in super::super) fn resolve(
        resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, PartSchema>,
    ) -> Result<Self, String> {
        Ok(Self {
            item: resolver.typed_entity(Part::reference()).ok_or("item")?,
            index: resolver
                .typed_managed_index(ItemBoxes::reference())
                .ok_or("item boxes")?,
        })
    }

    pub(in super::super) fn observe<C>(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, PartSchema>,
    ) -> Result<(), WorthQueryApplicationInvariantError<C>> {
        if !WATCH_DELTA.get() {
            return Ok(());
        }
        let index = planner.retain_managed_index(&self.index)?;
        let (before, after) = planner.observed_source_delta(&index, &self.item)?;
        DELTAS.with_borrow_mut(|deltas| deltas.push((before.len(), after.len())));
        Ok(())
    }
}
