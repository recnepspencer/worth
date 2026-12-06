//! Required work is durable data; installed executors and World issue live custody.
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_foundational_identities::facade::CanonicalDigestId;

pub(super) mod codec;
pub(super) mod fold;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryOutputSourceObligation {
    pub commit: DurableCompositeCommitIdentity,
    pub revision: CanonicalDigestId,
    pub root: String,
    pub branch: String,
    pub lifecycle: u64,
    pub generation: u64,
    pub scope: (u32, u64, u32),
    pub key: [u8; 32],
    pub intent: String,
    pub discovery_recipe: Option<Vec<u8>>,
    pub bindings: Option<Vec<([u8; 32], (u32, u64, u32))>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QueryOutputSourceRecord {
    Bind {
        commit: DurableCompositeCommitIdentity,
        sources: Vec<([u8; 32], (u32, u64, u32))>,
    },
    Retain(QueryOutputSourceObligation),
    Discharge {
        commit: DurableCompositeCommitIdentity,
    },
}

/// The position is the shared journal's acquire position, never a runtime ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryOutputDemandObligation {
    pub acquire_position: std::num::NonZeroU64,
    pub revision: CanonicalDigestId,
    pub family: String,
    pub producer: String,
    pub query: [u8; 32],
    pub branch: String,
    pub basis: DurableCompositeCommitIdentity,
    pub root: [u8; 16],
    /// Encoded admitted parameter values, re-admitted by the installed query.
    pub parameters: Vec<u8>,
    pub scope: Vec<u8>,
    pub performed_sources: Vec<DurableCompositeCommitIdentity>,
    pub prerequisites: Vec<std::num::NonZeroU64>,
    pub checkpoint_prerequisites: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QueryOutputDemandRecord {
    DomainDenied {
        acquire_position: std::num::NonZeroU64,
        failure: Vec<u8>,
    },
    Retain(QueryOutputDemandObligation),
    Links {
        acquire_position: std::num::NonZeroU64,
        performed_sources: Vec<DurableCompositeCommitIdentity>,
        prerequisites: Vec<std::num::NonZeroU64>,
        checkpoint_prerequisites: Vec<Vec<u8>>,
    },
    Discharge {
        acquire_position: std::num::NonZeroU64,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct OutputDemandSubject {
    revision: CanonicalDigestId,
    family: String,
    producer: String,
    query: [u8; 32],
    basis: DurableCompositeCommitIdentity,
    branch: String,
    root: [u8; 16],
    parameters: Vec<u8>,
    scope: Vec<u8>,
}
impl QueryOutputDemandObligation {
    pub(crate) fn subject(&self) -> OutputDemandSubject {
        OutputDemandSubject {
            revision: self.revision,
            family: self.family.clone(),
            producer: self.producer.clone(),
            query: self.query,
            basis: self.basis,
            branch: self.branch.clone(),
            root: self.root,
            parameters: self.parameters.clone(),
            scope: self.scope.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryAcceptedOutputRecord<Payload = Vec<u8>> {
    pub commit: DurableCompositeCommitIdentity,
    pub branch: String,
    pub producer: String,
    pub scope: (u32, u64, u32),
    pub partition: [u8; 32],
    /// An owned publication can be selected again by Native branch navigation.
    pub source_scope_owned: bool,
    pub payload: Payload,
}

/// Content identity carried by durable obligation records. The Store owns the
/// bytes and validates this identity when it opens the selected member.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct QueryOutputBlob {
    pub sha256: [u8; 32],
    pub bytes: u64,
}

pub type QueryAcceptedOutputReference = QueryAcceptedOutputRecord<QueryOutputBlob>;

type AcceptedOutputSlot = (
    String,
    String,
    (u32, u64, u32),
    [u8; 32],
    Option<DurableCompositeCommitIdentity>,
);

impl<Payload> QueryAcceptedOutputRecord<Payload> {
    pub fn slot(&self) -> AcceptedOutputSlot {
        (
            self.branch.clone(),
            self.producer.clone(),
            self.scope,
            self.partition,
            self.source_scope_owned.then_some(self.commit),
        )
    }

    pub fn try_map_payload<Output, Error>(
        self,
        map: impl FnOnce(Payload) -> Result<Output, Error>,
    ) -> Result<QueryAcceptedOutputRecord<Output>, Error> {
        Ok(QueryAcceptedOutputRecord {
            commit: self.commit,
            branch: self.branch,
            producer: self.producer,
            scope: self.scope,
            partition: self.partition,
            source_scope_owned: self.source_scope_owned,
            payload: map(self.payload)?,
        })
    }
}

/// Describes the live blob references at a complete journal prefix. The
/// adapter must match the prefix with its Store before removing membership.
#[derive(Debug)]
pub struct QueryOutputBlobReferences {
    position: u64,
    payload_digest: [u8; 32],
    retained: std::collections::BTreeSet<QueryOutputBlob>,
}

impl QueryOutputBlobReferences {
    pub const fn position(&self) -> u64 {
        self.position
    }

    pub const fn payload_digest(&self) -> [u8; 32] {
        self.payload_digest
    }

    pub fn retained(&self) -> &std::collections::BTreeSet<QueryOutputBlob> {
        &self.retained
    }
}

impl super::QueryObligationLedger {
    pub fn output_blob_references(&self) -> QueryOutputBlobReferences {
        let output = super::ledger_inspect::output(self);
        QueryOutputBlobReferences {
            position: self.position(),
            payload_digest: self.payload_digest(),
            retained: output
                .accepted
                .values()
                .chain(output.prepared_settlements.values().flatten())
                .map(|row| row.payload)
                .collect(),
        }
    }
}
