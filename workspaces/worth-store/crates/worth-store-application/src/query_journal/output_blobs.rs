//! Store holds output bytes as extent-backed chunks in an anchored member set.
//! Query publishes references only after this anchor selects the bytes. A
//! complete journal fold, serialized with the publisher, defines reclamation.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use sha2::{Digest, Sha256};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecordName,
    AnchoredRecordPublication, AnchoredRecords, PhysicalMutationDeadline, ServingPhysicalRuntime,
};

const MAGIC: &[u8; 8] = b"WQOUTBL1";
const ENTRY_BYTES: usize = 40;
/// Output chunks are the Home budget's chunk size, so they always fit one
/// WAL append and the frame cache's chunk working set.
const CHUNK_BYTES: usize = crate::open::physical_admission::BUDGET.max_chunk_bytes() as usize;
const CATALOG_BYTES: u64 = 32 << 20;

/// Content identity stored in the Home's anchored output catalog.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct StoreOutputBlob {
    pub sha256: [u8; 32],
    pub bytes: u64,
}

#[derive(Debug)]
pub enum OutputBlobDenial {
    OwnerUnavailable,
    EmptyPayload,
    UnknownBlob,
    MalformedCatalog,
    Checksum,
    PublicationPending,
    Storage(String),
    Execution(worth_execution::WorkCeilingDenial),
}
use OutputBlobDenial as Denial;

/// Access to extent-backed output blobs of the issuing Home.
pub struct HomeOutputBlobs(std::sync::Weak<ServingPhysicalRuntime>);

impl HomeOutputBlobs {
    pub(crate) fn new(serving: &std::sync::Arc<ServingPhysicalRuntime>) -> Self {
        Self(std::sync::Arc::downgrade(serving))
    }

    pub fn retain(
        &self,
        request: &ExecutionRequest<'_, '_>,
        payloads: Vec<Vec<u8>>,
    ) -> Result<Vec<StoreOutputBlob>, OutputBlobDenial> {
        let serving = self.0.upgrade().ok_or(Denial::OwnerUnavailable)?;
        retain(&serving, request, payloads)
    }

    pub fn read(
        &self,
        request: &ExecutionRequest<'_, '_>,
        blob: StoreOutputBlob,
    ) -> Result<Vec<u8>, OutputBlobDenial> {
        let serving = self.0.upgrade().ok_or(Denial::OwnerUnavailable)?;
        read(&serving, request, blob)
    }

    pub fn reconcile(
        &self,
        request: &ExecutionRequest<'_, '_>,
        retained: &BTreeSet<StoreOutputBlob>,
    ) -> Result<(), OutputBlobDenial> {
        let serving = self.0.upgrade().ok_or(Denial::OwnerUnavailable)?;
        reconcile(&serving, request, retained)
    }
}

struct Catalog {
    generation: u64,
    blobs: BTreeMap<StoreOutputBlob, Range<usize>>,
    members: Vec<AnchoredRecordMemberLocator>,
}

impl Catalog {
    fn load(records: &AnchoredRecords<'_>) -> Result<Self, Denial> {
        let Some(current) = records.read(name(), CATALOG_BYTES).map_err(storage)? else {
            return Ok(Self {
                generation: 0,
                blobs: BTreeMap::new(),
                members: Vec::new(),
            });
        };
        let (membership, bytes) = current.into_parts();
        let bytes = bytes.strip_prefix(MAGIC).ok_or(Denial::MalformedCatalog)?;
        let mut entries = bytes.chunks_exact(ENTRY_BYTES);
        if !entries.remainder().is_empty() {
            return Err(Denial::MalformedCatalog);
        }
        let mut start: usize = 0;
        let mut blobs = BTreeMap::new();
        for entry in &mut entries {
            let blob = StoreOutputBlob {
                sha256: entry[..32].try_into().expect("digest field"),
                bytes: u64::from_le_bytes(entry[32..].try_into().expect("length field")),
            };
            let count = usize::try_from(blob.bytes.div_ceil(CHUNK_BYTES as u64))
                .map_err(|_| Denial::MalformedCatalog)?;
            let end = start.checked_add(count).ok_or(Denial::MalformedCatalog)?;
            let members = membership
                .members()
                .get(start..end)
                .ok_or(Denial::MalformedCatalog)?;
            if count == 0 || !chunk_lengths_match(blob.bytes, members) {
                return Err(Denial::MalformedCatalog);
            }
            if blobs.insert(blob, start..end).is_some() {
                return Err(Denial::MalformedCatalog);
            }
            start = end;
        }
        if start != membership.members().len() {
            return Err(Denial::MalformedCatalog);
        }
        Ok(Self {
            generation: membership.version().generation(),
            blobs,
            members: membership.into_members(),
        })
    }
}

fn retain(
    serving: &ServingPhysicalRuntime,
    request: &ExecutionRequest<'_, '_>,
    payloads: Vec<Vec<u8>>,
) -> Result<Vec<StoreOutputBlob>, Denial> {
    let records = serving.anchored_records().map_err(storage)?;
    let catalog = Catalog::load(&records)?;
    let mut retained = Vec::with_capacity(payloads.len());
    let mut added = BTreeMap::new();
    for payload in payloads {
        request.consult().map_err(Denial::Execution)?;
        if payload.is_empty() {
            return Err(Denial::EmptyPayload);
        }
        let blob = StoreOutputBlob {
            sha256: Sha256::digest(&payload).into(),
            bytes: payload.len() as u64,
        };
        if !catalog.blobs.contains_key(&blob) {
            added.entry(blob).or_insert(payload);
        }
        retained.push(blob);
    }
    if !added.is_empty() {
        let mut header = MAGIC.to_vec();
        let mut members = Vec::new();
        for (blob, range) in &catalog.blobs {
            record_blob(&mut header, *blob);
            carry(&mut members, &catalog.members[range.clone()]);
        }
        for (blob, payload) in added {
            record_blob(&mut header, blob);
            for bytes in payload.chunks(CHUNK_BYTES) {
                request.consult().map_err(Denial::Execution)?;
                members.push(AnchoredRecordMember::New {
                    key: Sha256::digest(bytes).into(),
                    bytes: bytes.to_vec(),
                });
            }
        }
        publish(&records, request, catalog.generation, header, members)?;
    }
    Ok(retained)
}

fn read(
    serving: &ServingPhysicalRuntime,
    request: &ExecutionRequest<'_, '_>,
    blob: StoreOutputBlob,
) -> Result<Vec<u8>, Denial> {
    let records = serving.anchored_records().map_err(storage)?;
    let catalog = Catalog::load(&records)?;
    let range = catalog.blobs.get(&blob).ok_or(Denial::UnknownBlob)?;
    let len = usize::try_from(blob.bytes).map_err(|_| Denial::MalformedCatalog)?;
    let mut result = Vec::with_capacity(len);
    for locator in &catalog.members[range.clone()] {
        request.consult().map_err(Denial::Execution)?;
        let bytes = records
            .read_member(name(), *locator, CHUNK_BYTES as u64)
            .map_err(storage)?;
        result.extend_from_slice(&bytes);
    }
    if result.len() != len || <[u8; 32]>::from(Sha256::digest(&result)) != blob.sha256 {
        return Err(Denial::Checksum);
    }
    Ok(result)
}

fn reconcile(
    serving: &ServingPhysicalRuntime,
    request: &ExecutionRequest<'_, '_>,
    retained: &BTreeSet<StoreOutputBlob>,
) -> Result<(), Denial> {
    let records = serving.anchored_records().map_err(storage)?;
    let catalog = Catalog::load(&records)?;
    if retained
        .iter()
        .any(|blob| !catalog.blobs.contains_key(blob))
    {
        return Err(Denial::UnknownBlob);
    }
    if retained.len() == catalog.blobs.len() {
        return Ok(());
    }
    let mut header = MAGIC.to_vec();
    let mut members = Vec::new();
    for blob in retained {
        record_blob(&mut header, *blob);
        carry(&mut members, &catalog.members[catalog.blobs[blob].clone()]);
    }
    publish(&records, request, catalog.generation, header, members)
}

fn chunk_lengths_match(bytes: u64, members: &[AnchoredRecordMemberLocator]) -> bool {
    let mut remaining = bytes;
    for member in members {
        let length = remaining.min(CHUNK_BYTES as u64);
        if member.length() != length {
            return false;
        }
        remaining -= length;
    }
    remaining == 0
}

fn record_blob(header: &mut Vec<u8>, blob: StoreOutputBlob) {
    header.extend_from_slice(&blob.sha256);
    header.extend_from_slice(&blob.bytes.to_le_bytes());
}

fn carry(members: &mut Vec<AnchoredRecordMember>, locators: &[AnchoredRecordMemberLocator]) {
    members.extend(
        locators
            .iter()
            .map(|&locator| AnchoredRecordMember::Carried { locator }),
    );
}

fn publish(
    records: &AnchoredRecords<'_>,
    request: &ExecutionRequest<'_, '_>,
    generation: u64,
    header: Vec<u8>,
    members: Vec<AnchoredRecordMember>,
) -> Result<(), Denial> {
    let milliseconds = crate::deadline::milliseconds(request, 120_000).map_err(storage)?;
    let deadline = PhysicalMutationDeadline::after_milliseconds(milliseconds)
        .ok_or(Denial::PublicationPending)?;
    records
        .publish(
            AnchoredRecordPublication::new(
                name(),
                generation,
                header,
                crate::open::physical_admission::placement(),
                deadline,
            )
            .with_members(members),
        )
        .map_err(storage)?;
    Ok(())
}

fn name() -> AnchoredRecordName {
    AnchoredRecordName::new("query.output-blobs").expect("static anchor name")
}

fn storage(cause: impl std::fmt::Debug) -> Denial {
    Denial::Storage(format!("{cause:?}"))
}
