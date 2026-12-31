//! Descriptors and tickets for a single attempt, shared by admission and storage.
use crate::Error;
use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_decl::WorthBinaryValue;
use worth_query_host::StagedBlobId;
use worth_value::encode_column;

/// Immutable metadata retained even when an attachment is released.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.part_identity")]
pub struct PartIdentity {
    pub key: u64,
    pub digest: [u8; 32],
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "worth.jobs.blob")]
pub struct JobBlob {
    handle: [u8; 32],
}

/// One staged pack: an independently held ticket per directory entry.
#[derive(Clone, WorthBinaryValue)]
#[worth(name = "worth.jobs.upload")]
pub(crate) struct Upload {
    pub tickets: Vec<StagedBlobId>,
    pub parts: Vec<PartIdentity>,
}

impl Upload {
    pub fn handle(&self) -> Result<JobBlob, Error> {
        Ok(JobBlob {
            handle: Derivation::new(Domain::Effect)
                .fixed(b"worth.jobs.upload\0")
                .fixed(encode_column(self)?.as_bytes())
                .finish(),
        })
    }
}

/// Only the tickets registered by this attempt, read by the admitting draft.
pub(crate) struct JobBlobs {
    pub uploads: Vec<Upload>,
}

impl JobBlobs {
    pub fn tickets(&self) -> Vec<StagedBlobId> {
        self.uploads
            .iter()
            .flat_map(|u| u.tickets.iter().copied())
            .collect()
    }
}
