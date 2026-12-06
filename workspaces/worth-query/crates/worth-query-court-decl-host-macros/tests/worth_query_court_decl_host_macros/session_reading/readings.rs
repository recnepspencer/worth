//! The readings the courts execute, each counting its own computations.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

use worth_query_decl::facade::{
    application_query::ApplicationQueryRootPath, application_schema::*, worth_query_operation,
    WorthQueryReading,
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryInvariantProjectionTraversalDenialKind as TraversalStop,
        WorthQueryReading as Reading,
    },
};

use super::schema::*;

type Reader<'a, 'b, O> = InspectProjectionReader<'a, 'b, BodySchema, O>;
type Computed<V> = Result<V, WorthQueryManagedComputationDenial<String>>;
type Interlude = Option<Box<dyn FnOnce() + Send>>;

/// Counts computations and may run one interlude inside the next of them.
#[derive(Clone, Default)]
pub struct Probe {
    state: Arc<ProbeState>,
    observation: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Default)]
struct ProbeState {
    computes: AtomicUsize,
    interlude: Mutex<Interlude>,
}

impl Probe {
    pub(super) fn observing(observation: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            observation: Some(Arc::new(observation)),
            ..Self::default()
        }
    }

    pub(super) fn observing_fields(&self) {
        if let Some(observation) = &self.observation {
            observation();
        }
    }

    pub fn computes(&self) -> usize {
        self.state.computes.load(Ordering::Relaxed)
    }

    pub fn during_next_compute(&self, interlude: impl FnOnce() + Send + 'static) {
        *self.state.interlude.lock().unwrap() = Some(Box::new(interlude));
    }

    pub(super) fn computing(&self) {
        self.state.computes.fetch_add(1, Ordering::Relaxed);
        let interlude = self.state.interlude.lock().unwrap().take();
        if let Some(interlude) = interlude {
            interlude();
        }
    }
}

fn stopped(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}

#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.orbit-order.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, stopped = String,
    reads(entities(Body), relations(NextBody))
)]
pub struct OrbitOrder;

impl Reading<BodySchema> for OrbitOrder {
    type Observation = Vec<u64>;
    type Value = Vec<u64>;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, OrbitOrderRead>,
        body: &Identity<BodySchema, Body>,
        (): &(),
    ) -> Result<Self::Observation, String> {
        let orbit = reader.orbit(NextBody::reference(), body).map_err(stopped)?;
        orbit
            .members()
            .map(|member| {
                reader
                    .field(&member, BodyRow::COL.id)
                    .ok_or_else(|| "orbit member id unavailable".to_owned())
            })
            .collect()
    }

    fn compute(&self, order: Self::Observation, _: &mut Checkpoint<'_>) -> Computed<Self::Value> {
        Ok(order)
    }
}

use super::derived_graph::LiveIntroductions;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.live-event-targets.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, stopped = String,
    reads(entities(Body), derived_relations(LiveIntroductions)), memoize(capacity = 4, bytes = 65_536)
)]
pub struct LiveEventTargets;

impl Reading<BodySchema> for LiveEventTargets {
    type Observation = Vec<u64>;
    type Value = Vec<u64>;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, LiveEventTargetsRead>,
        body: &Identity<BodySchema, Body>,
        (): &(),
    ) -> Result<Self::Observation, String> {
        reader
            .decision_derived_relations_from(LiveIntroductions::reference(), body)
            .map_err(stopped)?
            .iter()
            .map(|edge| {
                reader
                    .field(edge.to(), BodyRow::COL.id)
                    .ok_or_else(|| "event target id unavailable".to_owned())
            })
            .collect()
    }

    fn compute(
        &self,
        mut targets: Self::Observation,
        _: &mut Checkpoint<'_>,
    ) -> Computed<Self::Value> {
        targets.sort_unstable();
        Ok(targets)
    }
}

/// A body's size and the total area of its faces.
#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.display.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, parameters = u64, stopped = String,
    reads(entities(Body, Face), relations(BodyFace)), memoize(capacity = 2, bytes = 65_536)
)]
pub struct Display(pub Probe);

impl Reading<BodySchema> for Display {
    type Observation = (u64, Vec<u64>);
    type Value = u64;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, DisplayRead>,
        body: &Identity<BodySchema, Body>,
        _: &u64,
    ) -> Result<Self::Observation, String> {
        let size = reader
            .field(body, BodyRow::COL.size)
            .ok_or("a body has a size")?;
        self.0.observing_fields();
        let faces = reader
            .relations_from(BodyFace::reference(), body)
            .map_err(stopped)?;
        let areas = faces
            .iter()
            .map(|face| reader.field(face.to(), FaceRow::COL.area))
            .collect::<Option<_>>()
            .ok_or("a face has an area")?;
        Ok((size, areas))
    }

    fn compute(&self, (size, areas): (u64, Vec<u64>), _: &mut Checkpoint<'_>) -> Computed<u64> {
        self.0.computing();
        if size == REFUSED_SIZE {
            return Err(WorthQueryManagedComputationDenial::Owner("refused".into()));
        }
        Ok(size + areas.iter().sum::<u64>())
    }
}

/// The size [`Display`] refuses to compute.
pub const REFUSED_SIZE: u64 = 999;

/// The area of the face holding one code, when any face does.
#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.face-area.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, parameters = u64, stopped = String,
    reads(entities(Body, Face)), memoize(capacity = 8, bytes = 65_536)
)]
pub struct FaceArea(pub Probe);

impl Reading<BodySchema> for FaceArea {
    type Observation = Option<u64>;
    type Value = Option<u64>;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, FaceAreaRead>,
        _: &Identity<BodySchema, Body>,
        code: &u64,
    ) -> Result<Option<u64>, String> {
        let face = reader
            .resolve_optional_entity(FaceRow::COL.code, *code)
            .map_err(stopped)?;
        Ok(face.and_then(|face| reader.field(&face, FaceRow::COL.area)))
    }

    fn compute(&self, area: Option<u64>, _: &mut Checkpoint<'_>) -> Computed<Option<u64>> {
        self.0.computing();
        Ok(area)
    }
}

/// How many bodies touch a body, and how many its whole cluster holds.
#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.surroundings.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, stopped = String,
    reads(
        entities(Body), relations(Touches), derived_relations(Neighbours),
        component_sets(Clusters = touching())
    ),
    memoize(capacity = 8, bytes = 65_536)
)]
pub struct Surroundings(pub Probe);

/// Every body a cluster can reach, out from the one being read.
fn touching() -> ApplicationQueryRootPath<BodySchema, Body, Body> {
    ApplicationQueryRootPath::from(Body::reference()).forward_closure(Touches::reference())
}

impl Reading<BodySchema> for Surroundings {
    type Observation = (usize, usize);
    type Value = (usize, usize);

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, SurroundingsRead>,
        body: &Identity<BodySchema, Body>,
        (): &(),
    ) -> Result<(usize, usize), String> {
        let neighbours = reader
            .decision_derived_relations_from(Neighbours::reference(), body)
            .map_err(stopped)?
            .len();
        let cluster = reader
            .component_of(Clusters::reference(), body)
            .map_err(stopped)?;
        Ok((neighbours, cluster.len()))
    }

    fn compute(&self, seen: (usize, usize), _: &mut Checkpoint<'_>) -> Computed<(usize, usize)> {
        self.0.computing();
        Ok(seen)
    }
}

/// Count the face groups reachable through touching bodies, or read one such group.
#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.reachable-face-groups.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, parameters = Option<u64>, stopped = GroupReadStop,
    reads(
        entities(Body, Face), relations(Touches, BodyFace, GroupedWith),
        component_sets(Groups = reachable_faces())
    ),
    memoize(capacity = 8, bytes = 65_536)
)]
pub struct ReachableFaceGroups(pub Probe);

#[derive(Debug)]
pub enum GroupReadStop {
    MemberLookup,
    Component(TraversalStop),
}

fn reachable_faces() -> ApplicationQueryRootPath<BodySchema, Body, Face> {
    ApplicationQueryRootPath::from(Body::reference())
        .forward_closure(Touches::reference())
        .forward(BodyFace::reference())
}

impl Reading<BodySchema> for ReachableFaceGroups {
    type Observation = usize;
    type Value = usize;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, ReachableFaceGroupsRead>,
        _: &Identity<BodySchema, Body>,
        member: &Option<u64>,
    ) -> Result<usize, GroupReadStop> {
        let answer = match *member {
            Some(id) => {
                let member = reader
                    .resolve_entity(FaceRow::COL.code, id)
                    .map_err(|_| GroupReadStop::MemberLookup)?;
                reader
                    .component_of(Groups::reference(), &member)
                    .map(|group| group.len())
            }
            None => reader.component_count(Groups::reference()),
        };
        answer.map_err(|cause| GroupReadStop::Component(cause.kind()))
    }

    fn compute(
        &self,
        count: usize,
        _: &mut Checkpoint<'_>,
    ) -> Result<usize, WorthQueryManagedComputationDenial<GroupReadStop>> {
        self.0.computing();
        Ok(count)
    }
}

worth_query_operation!(
    pub UndisclosedRead for BodySchema, input UnitApplicationValueBinding;
    access { read_entities: [Body]; }
);

macro_rules! governed_reading {
    ($(#[$meta:meta])* $name:ident => $operation:ty) => {
        $(#[$meta])*
        pub struct $name(pub Probe);

        impl Reading<BodySchema> for $name {
            type Observation = u64;
            type Value = u64;

            fn observe(
                &self,
                reader: &mut Reader<'_, '_, $operation>,
                body: &Identity<BodySchema, Body>,
                (): &(),
            ) -> Result<u64, String> {
                reader
                    .field(body, BodyRow::COL.size)
                    .ok_or_else(|| "a body has a size".to_owned())
            }

            fn compute(&self, size: u64, _: &mut Checkpoint<'_>) -> Computed<u64> {
                self.0.computing();
                Ok(size)
            }
        }
    };
}

governed_reading! {
    /// Keeps each principal's answers apart.
    #[derive(WorthQueryReading)]
    #[worth_query(
        schema = BodySchema, identity = "session-reading.governed.v1", scope = Body,
        root = BodyRow::COL.id, context = Desk, stopped = String,
        reads(entities(Body), authorize(super::program::GovernedAuthorization)),
        memoize(capacity = 8, bytes = 65_536, disclosure_scope_key = principal)
    )]
    Governed => GovernedRead
}

governed_reading! {
    /// Would show one principal's answer to another.
    #[derive(WorthQueryReading)]
    #[worth_query(
        schema = BodySchema, identity = "session-reading.undisclosed.v1", scope = Body,
        operation = UndisclosedRead, root = BodyRow::COL.id, context = Desk, stopped = String,
        memoize(capacity = 8, bytes = 65_536)
    )]
    Undisclosed => UndisclosedRead
}
