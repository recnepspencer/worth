//! A spatial index whose curved edges stay reachable beside tight boxes, a
//! stock box index with a row refinement, and one fold read three ways.
mod broadphase_court;
mod decision_hits;
mod edge_boxes;
mod exact;
mod fold_court;
pub(crate) mod indexed_scope;
mod maintenance_court;
mod merge_court;
mod ordinary_scope;
mod pinned_snapshot_court;
mod program;
mod provider_court;
mod schema;
mod survey;
mod workspace_navigation_court;

use std::sync::Arc;

use edge_boxes::ProviderState;
use program::{local_owner, open, SpatialProgram};
use schema::*;
use worth_query_decl::facade::application_schema::CanonicalF64;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, ordered_index::WorthQueryBox3DF64,
};
use worth_query_host::{Home, Session};

type Edges = Vec<(u64, [f64; 3], [f64; 3])>;

struct Studio3D {
    home: Home<SpatialProgram>,
    clock: WorthQueryAdmissionClock,
    state: Arc<ProviderState>,
}

impl Studio3D {
    fn new(edges: Edges) -> Self {
        let clock = WorthQueryAdmissionClock::system();
        let state = Arc::new(ProviderState::default());
        let home = open(edges, &state, &clock);
        let studio = Self { home, clock, state };
        let session = studio.session();
        session
            .ensure_index_ready(survey::everywhere())
            .expect("edge boxes ready");
        session
            .ensure_index_ready(FindBounds {
                model: MODEL.to_owned(),
                region: WorthQueryBox3DF64::from_f64([0.0; 3], [1.0; 3]),
            })
            .expect("edge bounds ready");
        studio.state.take_maintained();
        studio
    }

    fn session(&self) -> Session<'_, SpatialProgram> {
        self.home
            .local_session(local_owner(), &self.clock)
            .expect("local owner session")
    }
}

fn add(id: u64, min: [f64; 3], max: [f64; 3], radius: Option<f64>) -> AddEdge {
    let [min_x, min_y, min_z] = min.map(CanonicalF64::from_f64);
    let [max_x, max_y, max_z] = max.map(CanonicalF64::from_f64);
    AddEdge {
        model: MODEL.to_owned(),
        id,
        min_x,
        min_y,
        min_z,
        max_x,
        max_y,
        max_z,
        radius: radius.map(CanonicalF64::from_f64),
    }
}

fn find(min: [f64; 3], max: [f64; 3]) -> FindEdges {
    FindEdges {
        model: MODEL.to_owned(),
        region: WorthQueryBox3DF64::from_f64(min, max),
    }
}

fn ids(rows: &[EdgeView]) -> Vec<u64> {
    rows.iter().map(|row| row.id).collect()
}
