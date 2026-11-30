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
        WorthQueryReading as Reading,
    },
};

use super::schema::*;

type Reader<'a, 'b, O> = InspectProjectionReader<'a, 'b, BodySchema, O>;
type Computed<V> = Result<V, WorthQueryManagedComputationDenial<String>>;
type Interlude = Option<Box<dyn FnOnce() + Send>>;

/// Counts computations and may run one interlude inside the next of them.
#[derive(Clone, Default)]
pub struct Probe(Arc<ProbeState>);

#[derive(Default)]
struct ProbeState {
    computes: AtomicUsize,
    interlude: Mutex<Interlude>,
}

impl Probe {
    pub fn computes(&self) -> usize {
        self.0.computes.load(Ordering::Relaxed)
    }

    pub fn during_next_compute(&self, interlude: impl FnOnce() + Send + 'static) {
        *self.0.interlude.lock().unwrap() = Some(Box::new(interlude));
    }

    fn computing(&self) {
        self.0.computes.fetch_add(1, Ordering::Relaxed);
        let interlude = self.0.interlude.lock().unwrap().take();
        if let Some(interlude) = interlude {
            interlude();
        }
    }
}

fn stopped(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}

/// A body's size and the total area of its faces.
#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.display.v1", scope = Body,
    root = BodyRow::COL.id, context = Desk, parameters = u64, stopped = String,
    reads(entities(Body, Face), relations(BodyFace)), memoize(capacity = 2)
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
    reads(entities(Body, Face)), memoize(capacity = 8)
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
    memoize(capacity = 8)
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

worth_query_operation!(
    pub GovernedRead for BodySchema, input UnitApplicationValueBinding;
    access { read_entities: [Body]; }
);

macro_rules! governed_reading {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        pub struct $name(pub Probe);

        impl Reading<BodySchema> for $name {
            type Observation = u64;
            type Value = u64;

            fn observe(
                &self,
                reader: &mut Reader<'_, '_, GovernedRead>,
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
        operation = GovernedRead, root = BodyRow::COL.id, context = Desk, stopped = String,
        memoize(capacity = 8, disclosure_scope_key = principal)
    )]
    Governed
}

governed_reading! {
    /// Would show one principal's answer to another.
    #[derive(WorthQueryReading)]
    #[worth_query(
        schema = BodySchema, identity = "session-reading.undisclosed.v1", scope = Body,
        operation = GovernedRead, root = BodyRow::COL.id, context = Desk, stopped = String,
        memoize(capacity = 8)
    )]
    Undisclosed
}
