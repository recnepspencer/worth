//! The court's verdicts, each a check that answers why it failed, so the
//! slice asserts them and the mutant proofs show each one going red.

use cad_slice_court::{expected, read_mesh, Features, GeometryProducer, Placed};
use worth_query_decl::WorthProgram;
use worth_query_host::{BlobRef, Session};

/// The geometry producer ran exactly `allowed` times.
pub fn producer_ran(producer: &GeometryProducer, allowed: u64) -> Result<(), String> {
    match producer.calls() {
        calls if calls == allowed => Ok(()),
        calls => Err(format!(
            "the geometry producer ran {calls} times; {allowed} allowed"
        )),
    }
}

/// Every mesh digest but those of `edited` is bit-identical, and each
/// edited one changed.
pub fn unaffected_digests_kept(
    before: &[Option<BlobRef>],
    after: &[Option<BlobRef>],
    edited: &[usize],
) -> Result<(), String> {
    if before.len() != after.len() {
        return Err(format!("{} digests became {}", before.len(), after.len()));
    }
    let mut moved = Vec::new();
    for (body, (old, new)) in before.iter().zip(after).enumerate() {
        let changed = old != new;
        if changed != edited.contains(&body) {
            moved.push(body);
        }
    }
    match moved.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "bodies {moved:?} broke digest stability (edited: {edited:?})"
        )),
    }
}

/// Every placed body's mesh reads back as exactly the bytes producer
/// `version` makes from its current features: no integrity refusal, no
/// silent difference.
pub fn meshes_match_oracle<P: WorthProgram>(
    session: &Session<P>,
    placed: &[Placed],
    (features, version): (&[Features], u16),
) -> Result<(), String> {
    let mut faults = Vec::new();
    for (body, shape) in placed.iter().zip(features) {
        let oracle = expected(version, body.key, *shape).map_err(|e| e.to_string())?;
        match read_mesh(session, body) {
            Ok(Ok(bytes)) if bytes == oracle.mesh => {}
            Ok(Ok(_)) => faults.push(format!("{}: bytes differ from the oracle", body.key)),
            Ok(Err(refused)) => faults.push(format!("{}: read refused: {refused}", body.key)),
            Err(refused) => faults.push(format!("{}: open refused: {refused}", body.key)),
        }
    }
    match faults.is_empty() {
        true => Ok(()),
        false => Err(faults.join("; ")),
    }
}
