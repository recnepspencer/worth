//! Issue #423, the SACE storage pattern: 20,000 symbols imported in bounded
//! commits, ten branch forks and twenty delta commits on a Directory Home whose
//! automatic upkeep runs under the default maintenance allowance. Automatic
//! checkpoints land, close writes its own checkpoint, and a fresh open reads
//! every symbol on every branch.
mod many_row_capture;
mod symbols;

use super::fork;
use symbols::{commit, delta, describe, digests, import, open, timed, wal_bytes, WorldHome};
use worth_execution::ExecutionRequest;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_store_application::{
    ApplicationHomeCheckpointLimits as Limits, ApplicationHomeCheckpointOperation,
    ApplicationHomeCloseOutcome,
};

const SYMBOLS: usize = 20_000;
/// Half a KiB of source per symbol keeps the whole history inside what one
/// Complete checkpoint capture holds under the default 256 MiB allowance.
const SYMBOL_BYTES: usize = 512;
const PER_COMMIT: usize = 42;
const FORKS: usize = 10;
const DELTAS: usize = 20;
const SYMBOLS_PER_DELTA: usize = 16;
/// Upkeep every 4 MiB of uncovered payload, so the ~10 MiB import checkpoints
/// as it goes; maintenance keeps the default work and memory allowance.
const UPKEEP_PAYLOAD_BYTES: u64 = 4 << 20;

/// What the Home holds: symbols on main and each fork's rewritten symbols.
struct Authored {
    symbols: Vec<EntityId>,
    branches: Vec<(BranchId, Vec<EntityId>)>,
}

/// Author the SACE pattern, running upkeep after every advancement as the
/// Directory Host does; returns the authored identities and the checkpoints.
fn author(
    home: &WorldHome,
    operation: &ApplicationHomeCheckpointOperation,
    execution: &ExecutionRequest<'_, '_>,
) -> (Authored, usize) {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    let mut automatic = 0;
    let mut upkeep = |step: &str| match operation.automatic_checkpoint_maintenance(execution) {
        Ok(Some(_)) => automatic += 1,
        Ok(None) => {}
        Err(cause) => panic!("automatic checkpoint after {step}: {}", describe(&cause)),
    };
    let mut symbols = Vec::with_capacity(SYMBOLS);
    for first in (0..SYMBOLS).step_by(PER_COMMIT) {
        let batch = import(first..(first + PER_COMMIT).min(SYMBOLS), SYMBOL_BYTES);
        symbols.extend(commit(runtime, execution, &main, batch).expect("import commit"));
        upkeep("import");
    }
    assert_eq!(symbols.len(), SYMBOLS);
    let forks: Vec<_> = (0..FORKS).map(|i| BranchId(format!("fork-{i}"))).collect();
    for branch in &forks {
        fork(runtime, execution, &main, branch);
        upkeep("fork");
    }
    let mut touched = vec![Vec::new(); FORKS];
    for step in 0..DELTAS {
        let base = (step * 997) % (SYMBOLS - SYMBOLS_PER_DELTA);
        let chosen: Vec<_> = (base..base + SYMBOLS_PER_DELTA)
            .map(|symbol| (symbol, symbols[symbol]))
            .collect();
        let batch = delta(step, &chosen, SYMBOL_BYTES);
        commit(runtime, execution, &forks[step % FORKS], batch).expect("delta commit");
        touched[step % FORKS].extend(chosen.iter().map(|(_, entity)| *entity));
        upkeep("delta");
    }
    drop(upkeep);
    let branches = forks.into_iter().zip(touched).collect();
    (Authored { symbols, branches }, automatic)
}

/// Every symbol on main; each fork's rewritten symbols and a stride of the rest.
fn read_all(
    home: &WorldHome,
    authored: &Authored,
    execution: &ExecutionRequest<'_, '_>,
) -> Vec<Vec<[u8; 32]>> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    let mut reads = vec![digests(runtime, execution, &main, &authored.symbols)];
    for (branch, touched) in &authored.branches {
        let stride = authored.symbols.iter().step_by(97).copied();
        let sample: Vec<_> = touched.iter().copied().chain(stride).collect();
        reads.push(digests(runtime, execution, branch, &sample));
    }
    reads
}

#[test]
fn twenty_thousand_symbol_home_checkpoints_closes_and_reopens_every_branch() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("sace");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(&location, true, &execution);
    let limits = Limits::new(
        Limits::default().entries(),
        std::num::NonZeroU64::new(UPKEEP_PAYLOAD_BYTES).unwrap(),
    );
    // The first upkeep installs the Home's maintenance worker under `limits`.
    let operation = home.home.checkpoint_operation(limits).unwrap();
    let (authored, automatic) = timed("import, forks and deltas", || {
        author(&home, &operation, &execution)
    });
    drop(operation);
    eprintln!(
        "issue-423 automatic checkpoints: {automatic}; WAL bytes before close: {}",
        wal_bytes(&location)
    );
    assert!(automatic > 0, "upkeep wrote no automatic checkpoint");
    let before = read_all(&home, &authored, &execution);
    // The closed Home and everything its close outcome retains are released
    // before the reopen, as a process that closed it would.
    let checkpoint = {
        let home = home;
        let closed = timed("close", || home.home.close(&execution));
        let Ok(ApplicationHomeCloseOutcome::Closed { checkpoint, .. }) = closed else {
            panic!("quiescent 20k-symbol Home must close");
        };
        checkpoint.expect("close writes its own checkpoint")
    };
    eprintln!(
        "issue-423 close checkpoint generation {}; WAL bytes at reopen: {}",
        checkpoint.generation(),
        wal_bytes(&location)
    );
    let home = timed("reopen", || open(&location, false, &execution));
    assert_eq!(read_all(&home, &authored, &execution), before);
    crate::durable_run::world::close(home, &execution);
}
