use worth_store_physical_format::{
    decode_extent_chunk, DurableExtentManifest, DurableExtentRecordPlacement,
    ExtentArenaFrameLayout, ExtentChunkFrame, ExtentFrameDenial, MembershipManifestDenial,
    RecordArtifactFile, EXTENT_ARENA_MANIFEST_FRAME_BYTES,
};

use super::Records;
use crate::{root::record_path, InspectionDenial as Denial};

const SUBJECT: &str = "extent";

impl Records<'_> {
    pub(super) fn visit_extent(
        &self,
        placement: DurableExtentRecordPlacement,
        visit: &mut dyn FnMut(&[u8]) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        let range = placement.arena_range();
        let path = record_path(
            "arenas",
            RecordArtifactFile::ExtentArena {
                arena: range.arena().get(),
            },
        );
        let mut file = self.media.artifact(&path, SUBJECT)?;
        let bytes = file.read_at(
            range.offset(),
            EXTENT_ARENA_MANIFEST_FRAME_BYTES,
            self.budget / 4,
        )?;
        let (manifest, format) =
            DurableExtentManifest::decode(&bytes).map_err(|denial| match denial {
                MembershipManifestDenial::Frame(frame) => Denial::frame(SUBJECT, frame),
                _ => Denial::damaged(SUBJECT),
            })?;
        let damage = || Denial::damaged("extent_placement");
        let layout =
            ExtentArenaFrameLayout::new(format, manifest.alignment()).ok_or_else(damage)?;
        if format != self.format()
            || manifest.record() != placement.record()
            || manifest.extent_cell() != placement.extent_cell()
            || manifest.logical_bytes() != placement.payload_bytes()
            || !layout.admits(range, manifest.chunk_count())
        {
            return Err(damage());
        }
        // The writer reserves whole strides and writes only the encoded frames.
        // The final stride's padding can lie beyond the end of the arena file.
        for ordinal in 1..=manifest.chunk_count() {
            let frame = ExtentChunkFrame::of(manifest, layout, ordinal).ok_or_else(damage)?;
            let bytes = file.read_at(
                range.offset() + frame.offset(),
                frame.length() as usize,
                self.budget / 4,
            )?;
            let (payload, format) =
                decode_extent_chunk(&bytes, frame.coordinate()).map_err(|denial| match denial {
                    ExtentFrameDenial::Frame(frame) => Denial::frame("extent_chunk", frame),
                    _ => Denial::damaged("extent_chunk"),
                })?;
            if format != self.format() || payload.len() != frame.payload_bytes() as usize {
                return Err(damage());
            }
            visit(payload)?;
        }
        file.finish()
    }
}
