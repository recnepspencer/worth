//! A reading grants one edge column and checks the ability at its related scope.
use std::sync::Arc;
use worth_query_decl::facade::{application_query::ApplicationQueryRootPath, WorthQueryReading};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantDecisionPlanDenialKind,
        WorthQueryInvariantEntityIdentity, WorthQueryReading as Reading, WorthQueryReadingDenial,
        WorthQuerySessionReadingDenial,
    },
    WorthQueryReadDenial,
};

use super::program::GovernBranches;
use super::*;

#[derive(Debug)]
pub enum Stop {
    Edge,
    Field(WorthQueryInvariantDecisionPlanDenialKind),
}

#[derive(WorthQueryReading)]
#[worth_query(
    schema = StockSchema, identity = "items.pin-reading.v1", scope = Item,
    root = ItemRow::COL.sku, context = Desktop, parameters = bool, stopped = Stop,
    reads(
        entities(Item), relations(Pinned),
        authorize(GovernBranches),
        scope_path(ApplicationQueryRootPath::from(Item::reference()).forward(ItemOwner::reference())),
        relation_fields(pin_weight()),
    ),
    memoize(capacity = 8, bytes = 65_536, disclosure_scope_key = principal)
)]
pub struct PinReading;

impl Reading<StockSchema> for PinReading {
    type Observation = Option<u64>;
    type Value = Option<u64>;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, StockSchema, PinReadingRead>,
        item: &WorthQueryInvariantEntityIdentity<StockSchema, Item>,
        caption: &bool,
    ) -> Result<Self::Observation, Stop> {
        let edges = reader
            .relations_from(Pinned::reference(), item)
            .map_err(|_| Stop::Edge)?;
        let [edge] = edges.as_slice() else {
            return Err(Stop::Edge);
        };
        if *caption {
            reader
                .relation_field(edge, pin_caption())
                .map_err(|err| Stop::Field(err.kind()))?;
        }
        reader
            .relation_field(edge, pin_weight())
            .map_err(|err| Stop::Field(err.kind()))
    }

    fn compute(
        &self,
        weight: Self::Observation,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<Stop>> {
        Ok(weight)
    }
}

#[test]
fn a_governed_reading_admits_the_related_scope_and_only_the_declared_edge_column() {
    on_each_medium("reading-edge-scope", |room| {
        let main = room.main();
        room.edit(main, "bolt", Edit::Pin("heavy".into(), 5));
        let bolt = "bolt".to_owned();
        let owner = room.session();
        let warm = owner.read::<PinReading>(&bolt, &false).unwrap();
        assert_eq!(*warm, Some(5));
        assert!(Arc::ptr_eq(
            &warm,
            &owner.read::<PinReading>(&bolt, &false).unwrap()
        ));

        let reviewer = room.session_of("reviewer");
        let other = reviewer.read::<PinReading>(&bolt, &false).unwrap();
        assert_eq!(*other, Some(5));
        assert!(!Arc::ptr_eq(&warm, &other));
        let counsel = room.session_of("counsel");
        let refusal = |root: &String| {
            let Err(WorthQueryReadDenial::Reading(WorthQuerySessionReadingDenial::Authorization(
                denial,
            ))) = counsel.read::<PinReading>(root, &false)
            else {
                panic!("the reading refuses a principal without the related ability");
            };
            (denial.kind(), denial.subject().to_owned())
        };
        assert_eq!(refusal(&bolt), refusal(&"nut".to_owned()));
        assert!(matches!(
            owner.read::<PinReading>(&bolt, &true),
            Err(WorthQueryReadDenial::Reading(
                WorthQuerySessionReadingDenial::Reading(WorthQueryReadingDenial::Observation(
                    Stop::Field(
                        WorthQueryInvariantDecisionPlanDenialKind::UndeclaredDecisionTarget
                    )
                ))
            ))
        ));
        assert!(matches!(
            owner.read::<PinReading>(&"nut".to_owned(), &false),
            Err(WorthQueryReadDenial::Reading(
                WorthQuerySessionReadingDenial::Authorization(_)
            ))
        ));

        {
            let pinned = owner.pin_snapshot().unwrap();
            room.edit(main, "bolt", Edit::PinWeight("heavy".into(), 9));
            assert_eq!(*owner.read::<PinReading>(&bolt, &false).unwrap(), Some(9));
            assert_eq!(*pinned.read::<PinReading>(&bolt, &false).unwrap(), Some(5));
        }
        let room = room.reopened();
        assert_eq!(
            *room.session().read::<PinReading>(&bolt, &false).unwrap(),
            Some(9)
        );
    });
}
