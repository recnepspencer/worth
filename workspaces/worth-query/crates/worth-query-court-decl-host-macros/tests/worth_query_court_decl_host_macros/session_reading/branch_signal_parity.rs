//! Exact derived-reading work across Memory and cold Directory branch heads.
use super::{program, readings::Probe, schema::*};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
use worth_query_decl::facade::{application_schema::*, worth_query_operation, WorthQueryReading};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    branches::{
        BranchName, BranchReadingDelivery, BranchSignalRoot, SignalReadingInputs,
        SignalReadingTopology, WorthQuerySignalReadingEvaluator,
    },
    primary_graph::{
        InspectProjectionReader, ObservationPolicy, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryReading as Reading,
    },
    WorthQueryHomeCloseOptions,
};

worth_query_operation!(
    pub BranchDagRead for BodySchema, input UnitApplicationValueBinding;
    access { read_entities: [Body]; read_relations: [NextBody]; }
);

const NODE_COUNT: usize = 200;
const PREDECESSORS: [[usize; 1]; NODE_COUNT] = {
    let mut edges = [[0]; NODE_COUNT];
    let mut index = 1;
    while index < NODE_COUNT {
        edges[index] = [index - 1];
        index += 1;
    }
    edges
};
const DAG: [&[usize]; NODE_COUNT] = {
    let mut edges: [&[usize]; NODE_COUNT] = [&[]; NODE_COUNT];
    edges[2] = &[0, 1];
    let mut index = 3;
    while index < NODE_COUNT {
        edges[index] = &PREDECESSORS[index];
        index += 1;
    }
    edges
};

#[derive(WorthQueryReading)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.branch-dag.v1", scope = Body,
    operation = BranchDagRead, root = BodyRow::COL.id, context = Desk, stopped = String
)]
pub(crate) struct BranchDag(pub Probe);

impl Reading<BodySchema> for BranchDag {
    const SIGNAL_TOPOLOGY: Option<SignalReadingTopology> = Some(SignalReadingTopology::new(&DAG));
    type Observation = [u64; 2];
    type Value = u64;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, BodySchema, BranchDagRead>,
        body: &Identity<BodySchema, Body>,
        (): &(),
    ) -> Result<Self::Observation, String> {
        self.0.observing_fields();
        let id = reader.field(body, BodyRow::COL.id).ok_or("root id")?;
        let size = reader.field(body, BodyRow::COL.size).ok_or("root size")?;
        let orbit = reader
            .orbit(NextBody::reference(), body)
            .map_err(|cause| cause.to_string())?;
        let other = orbit
            .members()
            .find(|member| {
                reader
                    .field(member, BodyRow::COL.id)
                    .is_some_and(|other| other != id)
            })
            .ok_or("second body")?;
        let other_size = reader
            .field(&other, BodyRow::COL.size)
            .ok_or("second size")?;
        Ok([size, other_size])
    }

    fn compute(
        &self,
        [first, second]: Self::Observation,
        _: &mut Checkpoint<'_>,
    ) -> Result<u64, WorthQueryManagedComputationDenial<String>> {
        self.0.computing();
        Ok(first / 2 + second / 2)
    }

    fn signal_evaluator(
        &self,
    ) -> Option<
        &dyn WorthQuerySignalReadingEvaluator<
            Observation = [u64; 2],
            Value = u64,
            Stopped = String,
        >,
    > {
        Some(self)
    }
}

impl WorthQuerySignalReadingEvaluator for BranchDag {
    type Observation = [u64; 2];
    type Value = u64;
    type Stopped = String;

    fn source(&self, observation: &Self::Observation, node: usize) -> Vec<u8> {
        observation[node].to_le_bytes().to_vec()
    }

    fn compute_node(
        &self,
        node: usize,
        inputs: SignalReadingInputs<'_>,
        _: &mut Checkpoint<'_>,
    ) -> Result<Vec<u8>, WorthQueryManagedComputationDenial<String>> {
        self.0.computing();
        let decoded = |bytes| {
            self.decode_root(bytes).ok_or_else(|| {
                WorthQueryManagedComputationDenial::Owner(format!("invalid node {node} input"))
            })
        };
        let value = match inputs {
            SignalReadingInputs::Source(bytes) => decoded(bytes)? / 2,
            SignalReadingInputs::Derived(inputs) => {
                let mut sum = 0;
                for input in inputs {
                    sum += decoded(input)?;
                }
                sum
            }
        };
        Ok(value.to_le_bytes().to_vec())
    }

    fn decode_root(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}

#[test]
fn two_recomputations_and_198_shared_nodes_match_cold_directory() {
    let directory = crate::test_directory::TestDirectory::new("branch-signal-parity");
    let directory_home = directory.path().join("home");
    let clock = WorthQueryAdmissionClock::system();
    let key = BranchSignalRoot::<BodySchema, BranchDag>::new(program::BODY_IDS[0]);
    let name = BranchName::new("exp").unwrap();
    let mut memory = None;
    for path in [None, Some(directory_home.as_path())] {
        let observations = Arc::new(AtomicUsize::new(0));
        let probe = Probe::observing({
            let observations = Arc::clone(&observations);
            move || {
                observations.fetch_add(1, Ordering::Relaxed);
            }
        });
        let home = program::open_on(path, &clock, &probe, false).unwrap();
        assert!(home.clock().same_clock(&clock));
        let session = home
            .local_session(program::local(program::OWNERS[0]), home.clock())
            .unwrap();
        let branches = session.branches();
        let main = session.branch();
        let before = probe.computes();
        let (main_watch, initial) = branches
            .live_graph(&main)
            .unwrap()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_reading_with_initial::<BranchDag>(&key)
            .unwrap();
        assert_eq!(*initial, program::AREA);
        assert_eq!(probe.computes() - before, NODE_COUNT);
        assert_eq!(observations.load(Ordering::Relaxed), 1);
        drop(main_watch);
        if path.is_some() {
            let other = BranchSignalRoot::<BodySchema, BranchDag>::new(program::BODY_IDS[1]);
            let before_other = probe.computes();
            let answer = session.read::<BranchDag>(&other, &()).unwrap();
            assert_eq!(*answer, program::AREA);
            assert_eq!(probe.computes() - before_other, NODE_COUNT);
        }
        let parent_pages = path.map(overlay_branches);
        let parent_bytes = path.map(overlay_bytes);
        assert!(parent_pages.as_ref().is_none_or(|pages| pages.len() == 1));
        let copied = home.diagnostics().signal_nodes_copied_on_forks().unwrap();
        let basis = branches.observe(main).unwrap().revision();
        let exp = branches.create_branch(main, &name, basis).unwrap().branch();
        assert_eq!(path.map(overlay_branches), parent_pages);
        assert_eq!(
            home.diagnostics().signal_nodes_copied_on_forks(),
            Some(copied)
        );
        for body in &program::BODY_IDS[..2] {
            session
                .clone()
                .on_branch(exp)
                .run(Edit {
                    body: *body,
                    verb: Verb::Resize(program::AREA + 1),
                })
                .unwrap();
        }
        drop(session);
        let (home, probe) = if path.is_some() {
            assert!(home.close_with(WorthQueryHomeCloseOptions::DEFAULT).is_ok());
            let probe = Probe::default();
            (
                program::open_on(path, &clock, &probe, false).unwrap(),
                probe,
            )
        } else {
            (home, probe)
        };
        let session = home
            .local_session(program::local(program::OWNERS[0]), home.clock())
            .unwrap();
        let branches = session.branches();
        let main = session.branch();
        let exp = branches.branch(&name).unwrap().unwrap().branch();
        if path.is_some() {
            let before = probe.computes();
            let answer = session.read::<BranchDag>(&key, &()).unwrap();
            assert_eq!(*answer, program::AREA);
            let other = session
                .read::<BranchDag>(&program::BODY_IDS[1], &())
                .unwrap();
            assert_eq!(*other, program::AREA);
            assert_eq!(
                probe.computes(),
                before,
                "the cold main branch reuses its Directory page"
            );
        }
        let before = probe.computes();
        let (comparison, ledger) = session.with_work_ledger().record(|session| {
            session
                .branches()
                .compare_derived_to_target(&exp, &main, &key)
                .unwrap()
        });
        assert_eq!(comparison.recomputed_nodes_on_branch(), 2);
        assert_eq!(comparison.shared_unchanged_nodes(), 198);
        assert_eq!(ledger.signal_branch_recomputed::<BranchDag>(), 2);
        assert_eq!(ledger.signal_branch_shared::<BranchDag>(), 198);
        let performed = probe.computes() - before;
        if path.is_some() {
            assert_eq!(performed, 2, "cold target reuse must come from its sidecar");
        }
        let graph = branches.live_graph(&exp).unwrap();
        let mut watch = graph
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_reading::<BranchDag>(&key)
            .unwrap();
        let values = (
            comparison.branch_value().to_le_bytes(),
            comparison.target_value().to_le_bytes(),
            watch.current().unwrap().to_le_bytes(),
        );
        if let Some(memory) = memory {
            assert_eq!(values, memory);
        } else {
            memory = Some(values);
        }
        let outsider = home
            .local_session(program::local(program::OUTSIDER), &clock)
            .unwrap();
        let denied = outsider
            .branches()
            .compare_derived_to_target(&exp, &main, &key)
            .is_err();
        assert!(denied);
        assert!(outsider.branches().live_graph(&exp).is_err());
        assert!(matches!(
            outsider.read::<BranchDag>(&key, &()),
            Err(worth_query_host::facade::WorthQueryReadDenial::Reading(
                worth_query_host::facade::primary_graph::WorthQuerySessionReadingDenial::Authorization(_)
            )),
        ));
        let before_cutoff = probe.computes();
        session
            .clone()
            .on_branch(exp)
            .run(Edit {
                body: program::BODY_IDS[0],
                verb: Verb::Resize(program::AREA),
            })
            .unwrap();
        assert!(watch.next(Duration::ZERO).unwrap().is_none());
        assert_eq!(probe.computes() - before_cutoff, 1);
        session
            .clone()
            .on_branch(exp)
            .run(Edit {
                body: program::BODY_IDS[0],
                verb: Verb::Resize(15),
            })
            .unwrap();
        assert!(matches!(watch.next(super::PROMPTLY).unwrap(),
            Some(BranchReadingDelivery::Value(value)) if *value == 12));
        let branch_value = session
            .clone()
            .on_branch(exp)
            .read::<BranchDag>(&key, &())
            .unwrap();
        assert_eq!(*branch_value, 12);
        assert_eq!(
            *session.read::<BranchDag>(&key, &()).unwrap(),
            program::AREA
        );
        branches.delete_branch(&name).unwrap();
        let closed = matches!(
            watch.next(Duration::ZERO).unwrap(),
            Some(BranchReadingDelivery::BranchClosed)
        );
        assert!(closed);
        if let Some(path) = path {
            assert_eq!(overlay_branches(path).len(), 2);
            let funding = worth_execution::SerialRequest::from_memory(
                worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
                worth_execution::CancellationSource::new().token(),
                None,
            );
            home.storage()
                .reclaim_within_budget(
                    &worth_execution::ExecutionRequest::serial(&funding),
                    worth_query_host::facade::storage::PhysicalReclaimBudget::new(64, 64 << 20),
                )
                .unwrap()
                .unwrap();
            let reclaimed = path.join("families/signal-overlays").is_dir()
                && Some(overlay_branches(path)) == parent_pages
                && Some(overlay_bytes(path)) == parent_bytes;
            assert!(reclaimed);
            if let Some(trace) = std::env::var_os("WORTH_SIGNAL_HOST_PARITY_ITF") {
                let memory = memory.unwrap();
                let evidence = serde_json::json!({"states": [{}, {
                    "recomputed": ledger.signal_branch_recomputed::<BranchDag>(),
                    "shared": ledger.signal_branch_shared::<BranchDag>(),
                    "memoryValue": u64::from_le_bytes(memory.0),
                    "directoryValue": u64::from_le_bytes(values.0),
                    "watchValue": u64::from_le_bytes(values.2),
                    "coldComputes": performed,
                    "denied": denied, "closed": closed, "reclaimed": reclaimed,
                }]});
                std::fs::write(trace, evidence.to_string()).unwrap();
            }
        }
    }
}

fn overlay_branches(directory: &std::path::Path) -> std::collections::BTreeSet<std::ffi::OsString> {
    let media = directory.join("families/signal-overlays");
    if !media.exists() {
        return Default::default();
    }
    std::fs::read_dir(media)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

pub(crate) fn overlay_bytes(directory: &std::path::Path) -> u64 {
    fn bytes(directory: &std::path::Path) -> u64 {
        std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let metadata = entry.metadata().unwrap();
                if metadata.is_dir() {
                    bytes(&entry.path())
                } else {
                    metadata.len()
                }
            })
            .sum()
    }
    bytes(&directory.join("families/signal-overlays"))
}
