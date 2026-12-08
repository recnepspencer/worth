//! Crash fixtures for committed, unpublished-custody and pre-operation recovery.
use super::super::{protocol::Request, session::Session};
use super::oracle_verifier::{open_dir, prepare_prefix, TARGET_KEY, TARGET_VAL};
use super::seam_kill_sweep::{kill_at_seam, kill_at_seam_with_ctx};
use super::RestorableHome;
use super::BUILD_PRIMARY;
use std::path::Path;
use std::sync::{atomic::AtomicUsize, Arc};
use worth_execution::ExecutionRequest;
use worth_query_host::facade::primary_graph::WorthQueryApplicationIdempotencyResolution as Resolution;
use worth_query_testkit_application_oracle::facade::host_observation::requests;

pub(super) const PRE_OPERATION_CUT: &str = "mutate:1:before_wal";

pub(super) enum MutationCut {
    StoreSeam(String),
    AbandonedOriginal,
}

impl MutationCut {
    pub(super) fn label(&self) -> &str {
        match self {
            Self::StoreSeam(spec) => spec,
            Self::AbandonedOriginal => "abandoned-original",
        }
    }

    pub(super) fn kill(&self, location: &Path, (key, value): (u64, u64), build: &str, label: &str) {
        match self {
            Self::StoreSeam(spec) => {
                kill_at_seam_with_ctx(location, spec, key, value, build, label)
            }
            Self::AbandonedOriginal => {
                let channel = tempfile::tempdir().unwrap();
                let (mut session, opened) =
                    Session::start_with_build(location, channel.path(), 0, Some(build));
                assert_eq!((opened.initialized, opened.contacts), (0, 0), "{label}");
                let abandoned = session.send(Request::AbandonOriginal { key, value });
                let state = abandoned
                    .state
                    .expect("abandoned mutation reports its custody");
                assert_eq!(state.custody.len(), 1, "{label}: one abandoned effect");
                assert!(state.custody[0].original_effect.is_some(), "{label}");
                session.kill_live_with_ctx(label);
            }
        }
    }
}

/// Identify the physical WAL cut at which the World mutation is committed.
pub(super) fn discover_committed_wal_ordinal(execution: &ExecutionRequest<'_, '_>) -> usize {
    let probe = RestorableHome::prepare(|loc| prepare_prefix(loc, execution));
    for ordinal in 1..=8 {
        probe.restore();
        kill_at_seam(probe.location(), &format!("mutate:{ordinal}:after_wal"));
        if matches!(
            probe_resolution(probe.location(), execution),
            Resolution::RecoveredCommitted(_)
        ) {
            return ordinal;
        }
    }
    panic!("mutate must have a CommittedInFlight WAL cut");
}

fn probe_resolution(location: &Path, execution: &ExecutionRequest<'_, '_>) -> Resolution {
    let (home, _) = open_dir(location, None, Arc::new(AtomicUsize::new(0)), execution);
    let resolution = requests::resolve_original(home.runtime(), TARGET_KEY, TARGET_VAL).unwrap();
    drop(home);
    resolution
}

pub(super) fn prepare_committed_in_flight(
    committed_ordinal: usize,
    execution: &ExecutionRequest<'_, '_>,
) -> RestorableHome {
    RestorableHome::prepare(|loc| {
        prepare_prefix(loc, execution);
        kill_at_seam(loc, &format!("mutate:{}:after_wal", committed_ordinal));
    })
}

pub(super) fn prepare_unpublished_custody(execution: &ExecutionRequest<'_, '_>) -> RestorableHome {
    RestorableHome::prepare(|loc| {
        prepare_prefix(loc, execution);
        MutationCut::AbandonedOriginal.kill(
            loc,
            (TARGET_KEY, TARGET_VAL),
            BUILD_PRIMARY,
            "unpublished custody",
        );
    })
}

pub(super) fn prepare_pre_operation(execution: &ExecutionRequest<'_, '_>) -> RestorableHome {
    RestorableHome::prepare(|loc| {
        prepare_prefix(loc, execution);
        kill_at_seam(loc, PRE_OPERATION_CUT);
    })
}
