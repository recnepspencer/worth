use std::io::{self, Write};

use serde_json::json;
use worth_store_physical_format::integrity::PhysicalIntegrityObservationOutcome;

use super::{artifact, hex};
use crate::physical_runtime::ScrubStepReport;

impl ScrubStepReport {
    /// Streams one versioned diagnostic line. A sink failure can leave an
    /// incomplete final line. The continuation stays with the caller.
    pub fn write_ndjson_line(&self, out: &mut impl Write) -> io::Result<()> {
        self.write_line(out)
    }

    fn write_line(&self, out: &mut dyn Write) -> io::Result<()> {
        let header = json!({
            "protocol": "store.physical.integrity-observation",
            "version": 3,
            "store": hex(&self.store.bytes()),
            "complete": self.cursor.is_none(),
            "pages_verified": self.pages_verified,
            "extents_verified": self.extents_verified,
            "blob_chunks_verified": self.blob_chunks_verified,
            "wal_frames_verified": self.wal_frames_verified,
            "bytes_verified": self.bytes_verified,
            "bytes_read": self.bytes_read,
        });
        out.write_all(b"{")?;
        for (index, (key, value)) in header
            .as_object()
            .expect("step header object")
            .iter()
            .enumerate()
        {
            if index > 0 {
                out.write_all(b",")?;
            }
            serde_json::to_writer(&mut *out, key)?;
            out.write_all(b":")?;
            serde_json::to_writer(&mut *out, value)?;
        }
        out.write_all(b",\"findings\":[")?;
        for (index, finding) in self.findings.iter().enumerate() {
            if index > 0 {
                out.write_all(b",")?;
            }
            let row = artifact::project_outcome(
                finding.artifact(),
                PhysicalIntegrityObservationOutcome::Rejected(finding.rejection()),
                None,
            );
            serde_json::to_writer(&mut *out, &row)?;
        }
        out.write_all(b"]}\n")
    }
}
