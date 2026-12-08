//! A real process killed while a WAL-first commit or a checkpoint is parked
//! at a Store mutation seam recovers every acknowledged commit. A commit
//! parked before its WAL append recovers without it; one parked after its
//! WAL barrier (durable, not yet acknowledged) or after its committed root
//! advanced recovers with it, because the WAL alone carries it. A checkpoint
//! killed while writing back the collapsed chain's frames leaves those
//! writes unpublished, and recovery rebuilds the chain from the WAL.
use super::{append, open, payload, payload_count, payload_of};
use crate::media_case::with_world_serving;
use std::path::{Path, PathBuf};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::certification::CertificationPhysicalMutationCheckpoint as Seam;
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::PersistedRecordIdentity;

const CHILD_TEST: &str =
    "process::application::wal_first_commits::seam_kill_sweep::wal_first_seam_child";
const STOP_ENV: &str = "WORTH_WAL_FIRST_SEAM_STOP";
const LOCATION_ENV: &str = "WORTH_WAL_FIRST_SEAM_LOCATION";
const MARKERS_ENV: &str = "WORTH_WAL_FIRST_SEAM_MARKERS";
const ACKNOWLEDGED: u8 = 4;
const IN_FLIGHT: u8 = 0x55;
const BYTES: usize = 96;

/// Where the child parks before it is killed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// One more commit, parked at a commit seam.
    Commit(Seam),
    /// A Home checkpoint publishing the acknowledged chain, parked at a seam.
    Checkpoint(Seam),
}

const STOPS: [Stop; 4] = [
    Stop::Commit(Seam::BeforeWalAppend),
    Stop::Commit(Seam::AfterWalDurability),
    Stop::Commit(Seam::AfterCommittedRootAdvance),
    Stop::Checkpoint(Seam::DuringCheckpointFrameWriteback),
];

impl Stop {
    fn label(self) -> String {
        format!("{self:?}")
    }

    /// Whether the parked commit recovers: it does once its WAL frame is
    /// durable. A parked checkpoint carries no commit of its own.
    fn in_flight_recovers(self) -> Option<bool> {
        match self {
            Self::Commit(Seam::BeforeWalAppend) => Some(false),
            Self::Commit(_) => Some(true),
            Self::Checkpoint(_) => None,
        }
    }
}

fn encode(records: &[PersistedRecordIdentity]) -> Vec<u8> {
    records
        .iter()
        .flat_map(|record| {
            let mut bytes = record.allocation_epoch().to_vec();
            bytes.extend_from_slice(&record.ordinal().to_le_bytes());
            bytes
        })
        .collect()
}

fn decode(bytes: &[u8]) -> Vec<PersistedRecordIdentity> {
    bytes
        .chunks_exact(24)
        .map(|chunk| {
            PersistedRecordIdentity::new(
                chunk[..16].try_into().unwrap(),
                u64::from_le_bytes(chunk[16..].try_into().unwrap()),
            )
            .unwrap()
        })
        .collect()
}

/// Child: acknowledges `ACKNOWLEDGED` commits above a checkpoint, parks one
/// more commit or a checkpoint at the stop's seam, announces, and waits for
/// the parent's kill.
#[test]
fn wal_first_seam_child() {
    let Some(role) = std::env::var_os(STOP_ENV) else {
        return;
    };
    let stop = STOPS
        .into_iter()
        .find(|stop| Some(stop.label().as_str()) == role.to_str())
        .expect("a known stop");
    let location = PathBuf::from(std::env::var_os(LOCATION_ENV).unwrap());
    let markers = PathBuf::from(std::env::var_os(MARKERS_ENV).unwrap());
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(
        &location,
        StoreCommitDurability::StrictFullSync,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        let acknowledged = (1..=ACKNOWLEDGED)
            .map(|step| append(serving, [step; 32], &payload(step, BYTES)).persisted_records()[0])
            .collect::<Vec<_>>();
        std::fs::write(markers.join("acknowledged"), encode(&acknowledged)).unwrap();
        let seam = match stop {
            Stop::Commit(seam) | Stop::Checkpoint(seam) => seam,
        };
        let gate = serving.certification_pause_physical_mutation_at(seam);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let request = crate::workload::serial_request();
                let execution = ExecutionRequest::serial(&request);
                match stop {
                    Stop::Commit(_) => {
                        append(serving, [IN_FLIGHT; 32], &payload(IN_FLIGHT, BYTES));
                    }
                    Stop::Checkpoint(_) => {
                        let _ = home.home.checkpoint(&execution);
                    }
                }
            });
            let deadline = std::time::Instant::now() + crate::killed_child::PARK_DEADLINE;
            while !gate.await_arrival() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{stop:?}: the seam was never reached"
                );
            }
            crate::killed_child::announce(&markers.join("parked"), b"1");
            crate::killed_child::park()
        })
    })
}

/// Runs the child to `stop`, kills it there, and returns its Home location
/// and the commits it acknowledged.
fn kill_at(stop: Stop, directory: &Path) -> (PathBuf, Vec<PersistedRecordIdentity>) {
    let location = directory.join("home");
    let markers = directory.join("markers");
    std::fs::create_dir_all(&markers).unwrap();
    let role = PathBuf::from(stop.label());
    let end = crate::killed_child::run_and_kill(
        CHILD_TEST,
        &[
            (STOP_ENV, &role),
            (LOCATION_ENV, &location),
            (MARKERS_ENV, &markers),
        ],
        &markers.join("parked"),
        &markers.join("finished"),
    );
    assert_eq!(end, crate::killed_child::ChildEnd::KilledAtPark, "{stop:?}");
    let acknowledged = decode(&std::fs::read(markers.join("acknowledged")).unwrap());
    (location, acknowledged)
}

fn assert_acknowledged(
    home: &super::WorldHomeFixture,
    stop: Stop,
    acknowledged: &[PersistedRecordIdentity],
) {
    with_world_serving(home, |serving| {
        for (index, record) in acknowledged.iter().enumerate() {
            let step = index as u8 + 1;
            assert_eq!(
                payload_of(serving, *record),
                Some(payload(step, BYTES)),
                "{stop:?}: acknowledged commit {step} survives the kill"
            );
        }
    });
}

#[test]
fn a_process_killed_at_each_wal_first_seam_recovers_every_acknowledged_commit() {
    for stop in STOPS {
        let directory = tempfile::tempdir().unwrap();
        let (location, acknowledged) = kill_at(stop, directory.path());
        assert_eq!(acknowledged.len(), usize::from(ACKNOWLEDGED), "{stop:?}");
        let request = crate::workload::serial_request();
        let execution = ExecutionRequest::serial(&request);
        let durability = StoreCommitDurability::StrictFullSync;
        let home = open(&location, durability, false, &execution);
        assert_acknowledged(&home, stop, &acknowledged);
        let next = with_world_serving(&home, |serving| {
            if let Some(recovers) = stop.in_flight_recovers() {
                assert_eq!(
                    payload_count(serving, &payload(IN_FLIGHT, BYTES)),
                    usize::from(recovers),
                    "{stop:?}: the parked commit recovers exactly when its WAL frame is durable"
                );
            }
            // The recovered Home commits, checkpoints and closes cleanly.
            append(serving, [0x66; 32], &payload(0x66, BYTES)).persisted_records()[0]
        });
        home.home
            .checkpoint(&execution)
            .expect("Home checkpoint after recovery");
        crate::durable_run::world::close(home, &execution);
        let home = open(&location, durability, false, &execution);
        assert_acknowledged(&home, stop, &acknowledged);
        with_world_serving(&home, |serving| {
            assert_eq!(
                payload_of(serving, next),
                Some(payload(0x66, BYTES)),
                "{stop:?}"
            );
        });
        crate::durable_run::world::close(home, &execution);
    }
}
