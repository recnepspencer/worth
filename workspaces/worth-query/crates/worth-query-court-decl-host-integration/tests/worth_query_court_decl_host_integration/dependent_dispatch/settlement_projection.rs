//! A public settlement lookup also checks the nominal output payload.
use super::*;

struct ForeignChildConnection;

impl WorthQueryApplicationDependentOutputConnection<Schema> for ForeignChildConnection {
    type RootDemand = split_producer::parent::Demand;
    type Discovery = Read;
    type Demand = split_producer::leaf::Demand;
    const IDENTITY: &'static str =
        <split_program::SplitParentSplitChild as WorthQueryApplicationDependentOutputConnection<
            Schema,
        >>::IDENTITY;

    fn discovery_from_root(
        root: &Self::RootDemand,
    ) -> Result<Read, WorthQueryRequiredOutputConnectionDenial> {
        Ok(Read(root.0.clone()))
    }

    fn demands_from_discovery(
        row: &Row,
    ) -> Result<Vec<Self::Demand>, WorthQueryRequiredOutputConnectionDenial> {
        Ok(vec![split_producer::leaf::Demand(row.key.clone())])
    }
}

#[test]
fn same_connection_label_with_foreign_demand_yields_no_outputs() {
    let app = world::install(1, Selections::default());
    let (scope, principal) = world::authenticate(&app);
    let request = app.request(&principal, &scope);
    let settled = split_support::settle(&app, &request);

    assert!(settled
        .settlement()
        .outputs_for::<Schema, split_program::SplitParentSplitChild>()
        .next()
        .is_some());
    assert!(settled
        .settlement()
        .outputs_for::<Schema, ForeignChildConnection>()
        .next()
        .is_none());
    split_support::close(settled, &request);
}
