//! The laws a refusal and a cold reopen answer to.
//!
//! - Refusal Cleanliness: an action the home must refuse is refused, and
//!   moves no durable byte, no head, no wake of a live surface and nothing
//!   the reader reads, its posture included; and a cold reopen after it still reproduces the state
//!   before it, so nothing it left in memory alone was ever told.
//! - Cold Reopen Parity: closing the home and opening it cold from its
//!   media reproduces exactly what the reader read before through every
//!   lens, its head, its posture and the program's own observation.

use dst_court::Rng;
use worth_query_host::CommitId;
use worth_query_ops::DisclosureFingerprint;
use worth_query_ops::MediaCounterSnapshot;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::{e, writes, Certifiable, Twin};

/// What the reader of a twin reads at rest, entity ids included: equal
/// across a refusal and across a cold reopen.
#[derive(Debug, Eq, PartialEq)]
struct Rest {
    head: CommitId,
    posture: DisclosureFingerprint,
    lenses: Vec<String>,
    observed: String,
}

fn rest<W: Certifiable>(twin: &Twin<W>) -> Result<Rest, String> {
    let reader = twin.world.reader();
    let pin = reader.pin().map_err(e)?;
    let lenses = (twin.lenses.iter())
        .map(|lens| lens.fresh(reader))
        .collect::<Result<_, _>>()?;
    Ok(Rest {
        head: pin.commit(),
        posture: pin.disclosure_fingerprint().map_err(e)?,
        lenses,
        observed: twin.world.observe()?,
    })
}

/// What a refusal must leave as it was: beyond what the reader reads at
/// rest, the durable writes and every wake its open lenses delivered.
fn at_rest<W: Certifiable>(
    twin: &Twin<W>,
) -> Result<(MediaCounterSnapshot, Vec<Vec<u64>>, Rest), String> {
    let wakes = twin.lenses.iter().map(|lens| lens.wakes()).collect();
    Ok((writes(twin.world.home()), wakes, rest(twin)?))
}

/// Attempts a refused action drawn from `rng` in `twin`, then reopens it
/// cold: what was refused, and how.
pub(super) fn refused<W: Certifiable>(twin: &mut Twin<W>, rng: &mut Rng) -> Result<String, String> {
    let before = at_rest(twin)?;
    let said = twin.world.refuse(rng)?;
    let after = at_rest(twin)?;
    if after != before {
        return Err(format!(
            "refusal cleanliness: {said} moved the home: {before:?} -> {after:?}"
        ));
    }
    reopen(twin)?;
    let reopened = rest(twin)?;
    match reopened == before.2 {
        true => Ok(said),
        false => Err(format!(
            "refusal cleanliness: {said}, reopened cold, reads {reopened:?}, not {:?}",
            before.2
        )),
    }
}

/// Reopens `twin` cold, judged by Cold Reopen Parity.
pub(super) fn reopened<W: Certifiable>(twin: &mut Twin<W>) -> Result<(), String> {
    let before = rest(twin)?;
    reopen(twin)?;
    let after = rest(twin)?;
    match after == before {
        true => Ok(()),
        false => Err(format!(
            "cold reopen parity: the reader read {before:?}, and after reopening {after:?}"
        )),
    }
}

/// Reopens the world and the reader's lenses on it.
fn reopen<W: Certifiable>(twin: &mut Twin<W>) -> Result<(), String> {
    // A home closes only once nothing holds it.
    twin.lenses.clear();
    twin.world.reopen();
    twin.lenses = W::lenses(twin.world.reader())?;
    twin.posture = None;
    Ok(())
}
