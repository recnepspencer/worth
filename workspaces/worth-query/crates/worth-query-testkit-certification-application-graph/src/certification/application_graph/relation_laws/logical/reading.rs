//! The configured contribution retains a reading in the installed graph.
use super::*;
use std::convert::Infallible;

pub(super) struct ScopeReading;

impl<L: LawPolicy> WorthQueryReadingMeta<GraphSchema<L>> for ScopeReading {
    const IDENTITY: &'static str = "worth.query.relation-laws.scope-reading";
    const VERSION: u32 = 1;
    type Operation = operation::CheckUses;
    type Scope = GraphNode<GraphSchema<L>>;
    type Parameters = ();
    type Stopped = Infallible;
}

impl<L: LawPolicy> WorthQuerySimpleReading<GraphSchema<L>> for ScopeReading {
    type Value = ();

    fn read(
        &self,
        _: &mut InspectProjectionReader<'_, '_, GraphSchema<L>, Self::Operation>,
        _: &WorthQueryInvariantEntityIdentity<GraphSchema<L>, Self::Scope>,
        _: &(),
    ) -> Result<Self::Value, Self::Stopped> {
        Ok(())
    }
}

pub fn assert_installed(world: &court::World<Logical>) {
    let table = world.projection.readings().unwrap();
    assert!(table
        .get::<GraphSchema<Logical>, ScopeReading>(
            <super::super::program::GraphContribution<Logical> as ApplicationSchemaContribution<
                GraphSchema<Logical>,
            >>::IDENTITY
                .as_str()
        )
        .is_some());
}
