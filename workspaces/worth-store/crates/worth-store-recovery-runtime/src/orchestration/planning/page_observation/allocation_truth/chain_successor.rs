//! Absent targets of a WAL-first chain's later members. Each such member
//! planned over a root committed in memory on top of the selected root, so its
//! fresh inline pages lie above the selected allocation frontier: in a new
//! segment generation one, or in a later generation of the selected last
//! inline segment. Nothing here may name an artifact the selected root reads.

use super::*;
use worth_store_physical_format::RecordArtifactFile;

pub(super) fn admit_chain_successor_targets(
    root: &DurablePhysicalRootManifest,
    targets: &[&PhysicalRedoTarget],
    header: &DurableFreeSpaceManifestHeader,
    source_of: impl Fn(&PhysicalRedoTarget) -> Option<u64>,
) -> Result<(), PageObservationFailure> {
    let selected = root.generation();
    let last = root.last_inline_segment();
    for target in targets {
        let invalid = || PageObservationFailure::InvalidTarget(target.identity());
        let source = source_of(target).ok_or_else(invalid)?;
        if source <= selected {
            return Err(invalid());
        }
        let PhysicalRedoTargetIdentity::InlinePage {
            segment,
            page,
            generation,
        } = target.identity()
        else {
            continue;
        };
        let RecordArtifactFile::Segment {
            segment: artifact_segment,
            generation: artifact_generation,
        } = target.artifact()
        else {
            return Err(invalid());
        };
        if generation != 1 || page < header.next_page() || artifact_segment != segment {
            return Err(invalid());
        }
        let fresh_segment = segment >= header.next_segment() && artifact_generation == 1;
        // A later generation of the selected last segment is a new file the
        // selected root does not read; its generation cannot pass the
        // member's own candidate root.
        let later_generation = last.is_some_and(|last| {
            last.segment_id().get() == segment
                && artifact_generation > last.generation().get()
                && artifact_generation <= source.saturating_add(1)
        });
        if !fresh_segment && !later_generation {
            return Err(invalid());
        }
    }
    Ok(())
}
