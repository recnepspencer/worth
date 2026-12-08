//! Store admission of retained historical windows and sealed cursor positions.
use std::num::NonZeroUsize;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIdentity;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::{EntityId, PartitionId, VersionId};
use worth_relational::facade::storage::RelationalStorageSubject;
use worth_runtime_world::facade::{
    compute_resume_anchor_proof, CanonicalCursorKey, CanonicalKeyDomain, HistoricalReadDenial,
    SchemaVersionIdentity,
};

use super::authority::{HistoricalCursorAuthority, SEALED_QUERY_POSITION_BYTES};

const MAX_WINDOW_PREALLOC: usize = 64;
const MAX_QUERY_WINDOW_ROWS: usize = 256;

/// Expected admitted query contract + full admitted request-binding digest
/// (query + canonical parameters + scope + principal) + retained snapshot
/// identity verified on EVERY page (including page 1 and resume) — never
/// learned from receipts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmittedQueryWindowBinding {
    pub contract_digest: [u8; 32],
    pub request_binding_digest: [u8; 32],
    pub snapshot_version: VersionId,
}

/// A retained-source read limited by the cursor's width and memory ceiling.
pub struct HistoricalWindowRequest {
    resume: Option<(EntityId, [u8; 32])>,
    width: NonZeroUsize,
    maximum_projected_bytes: usize,
}

impl HistoricalWindowRequest {
    /// The maximum projected row bytes admitted for this read.
    pub const fn maximum_projected_bytes(&self) -> usize {
        self.maximum_projected_bytes
    }

    /// Carry the anchor to the Host's Query lowering boundary without disclosing it to callers.
    #[doc(hidden)]
    pub fn into_historical_window_parts(
        self,
    ) -> (Option<(EntityId, [u8; 32])>, NonZeroUsize, usize) {
        (self.resume, self.width, self.maximum_projected_bytes)
    }
}

/// The source's committed page receipt paired with the rows it measured.
pub struct AdmittedQueryWindowPage<Row> {
    rows: Vec<Row>,
    measured_bytes: Vec<usize>,
    row_heap_bytes: fn(&Row) -> usize,
    returned_rows: usize,
    binding: AdmittedQueryWindowBinding,
    started_at_beginning: bool,
    resume_anchor_proof: Option<[u8; 32]>,
    last_root: Option<EntityId>,
    has_more: bool,
}

impl<Row> AdmittedQueryWindowPage<Row> {
    /// The Host transfers the execution owner's receipt and rows together.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn carry_executed_historical_window(
        rows: Vec<Row>,
        measured_bytes: Vec<usize>,
        row_heap_bytes: fn(&Row) -> usize,
        returned_rows: usize,
        binding: AdmittedQueryWindowBinding,
        started_at_beginning: bool,
        resume_anchor_proof: Option<[u8; 32]>,
        last_root: Option<EntityId>,
        has_more: bool,
    ) -> Self {
        Self {
            rows,
            measured_bytes,
            row_heap_bytes,
            returned_rows,
            binding,
            started_at_beginning,
            resume_anchor_proof,
            last_root,
            has_more,
        }
    }
}

/// An application adapter over one pinned retained observation.
pub trait AdmittedQueryWindowSource<Row>: Send {
    fn read_window(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        window: HistoricalWindowRequest,
    ) -> Result<AdmittedQueryWindowPage<Row>, HistoricalReadDenial>;
}

pub(super) struct AdmittedQueryWindowStream<'a, Row> {
    source: Box<dyn AdmittedQueryWindowSource<Row> + 'a>,
    authority: HistoricalCursorAuthority,
    schema_version: SchemaVersionIdentity,
    expected_binding: AdmittedQueryWindowBinding,
    aad: Vec<u8>,
    streaming_window_bytes: usize,
    ordinal: u64,
    current_root: Option<EntityId>,
}

impl<'a, Row> AdmittedQueryWindowStream<'a, Row> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        source: Box<dyn AdmittedQueryWindowSource<Row> + 'a>,
        authority: HistoricalCursorAuthority,
        home_identity: HomeIdentity,
        commit_id: CommitId,
        query_digest: [u8; 32],
        schema_version: SchemaVersionIdentity,
        expected_binding: AdmittedQueryWindowBinding,
        initial_position: &CanonicalCursorKey,
        streaming_window_bytes: usize,
    ) -> Result<Self, HistoricalReadDenial> {
        let aad = build_position_aad(
            home_identity,
            commit_id,
            &query_digest,
            &expected_binding.request_binding_digest,
        );
        let (ordinal, current_root) =
            decode_sealed_query_position(initial_position, &authority, &aad)?;
        Ok(Self {
            source,
            authority,
            schema_version,
            expected_binding,
            aad,
            streaming_window_bytes: streaming_window_bytes.max(1),
            ordinal,
            current_root,
        })
    }

    pub(super) fn read_page(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        after: &CanonicalCursorKey,
        limit: usize,
    ) -> Result<(Vec<(CanonicalCursorKey, Row)>, bool), HistoricalReadDenial> {
        if execution.consult().is_err() {
            return Err(HistoricalReadDenial::RequestStopped);
        }
        let (expected_ordinal, expected_root) =
            decode_sealed_query_position(after, &self.authority, &self.aad)?;
        if expected_ordinal != self.ordinal || expected_root != self.current_root {
            return Err(corrupt());
        }
        let bounded_limit = limit.clamp(1, MAX_QUERY_WINDOW_ROWS);
        let width = NonZeroUsize::new(bounded_limit).expect("non-zero");

        let resume = self.current_root.map(|root| {
            let nonce = self
                .authority
                .derive_resume_anchor_nonce(self.ordinal, &self.aad);
            (root, nonce)
        });
        let expected_proof = resume.map(|(root, nonce)| {
            compute_resume_anchor_proof(
                &nonce,
                root,
                self.expected_binding.snapshot_version,
                &self.expected_binding.request_binding_digest,
            )
        });
        let page = self.source.read_window(
            execution,
            HistoricalWindowRequest {
                resume,
                width,
                maximum_projected_bytes: self.streaming_window_bytes,
            },
        )?;
        let rows = page.rows;

        // Validate EVERY receipt against upfront admitted query + retained basis
        // binding from page 1 and on resume (NEVER learn from receipts).
        if rows.len() != page.returned_rows
            || rows.len() != page.measured_bytes.len()
            || rows.len() > bounded_limit
        {
            return Err(corrupt());
        }
        if page.binding != self.expected_binding {
            return Err(HistoricalReadDenial::UnsupportedHistoricalMeaning {
                schema_version: self.schema_version.clone(),
            });
        }
        let expected_at_beginning = self.current_root.is_none();
        if page.started_at_beginning != expected_at_beginning
            || page.resume_anchor_proof != expected_proof
        {
            return Err(corrupt());
        }

        let mut total_projected_bytes = 0usize;
        for (row, measured) in rows.iter().zip(page.measured_bytes) {
            let typed_bytes = std::mem::size_of::<Row>().saturating_add((page.row_heap_bytes)(row));
            let row_bytes = measured.max(typed_bytes);
            total_projected_bytes = total_projected_bytes.saturating_add(row_bytes);
            if row_bytes > self.streaming_window_bytes
                || total_projected_bytes > self.streaming_window_bytes
            {
                return Err(HistoricalReadDenial::MemoryExhausted {
                    requested_bytes: total_projected_bytes.max(row_bytes) as u64,
                    allowance_bytes: self.streaming_window_bytes as u64,
                });
            }
        }

        let has_more = page.has_more;
        if rows.is_empty() {
            if has_more {
                return Err(corrupt());
            }
            return Ok((Vec::new(), false));
        }

        let count = rows.len();
        let final_ordinal = self.ordinal.checked_add(count as u64).ok_or_else(corrupt)?;
        let final_root = page.last_root.ok_or_else(corrupt)?;
        let sealed_position =
            self.authority
                .seal_query_cursor_position(final_ordinal, final_root, &self.aad);
        let final_key = encode_query_cursor_position(final_ordinal, Some(&sealed_position))
            .ok_or_else(corrupt)?;
        let (rt_ord, rt_root) =
            decode_sealed_query_position(&final_key, &self.authority, &self.aad)?;
        if rt_ord != final_ordinal || rt_root != Some(final_root) {
            return Err(corrupt());
        }

        let mut out = Vec::with_capacity(count.min(MAX_WINDOW_PREALLOC));
        for (idx, row) in rows.into_iter().enumerate() {
            let next_ord = self
                .ordinal
                .checked_add((idx + 1) as u64)
                .ok_or_else(corrupt)?;
            let key = if idx + 1 == count {
                final_key.clone()
            } else {
                encode_query_cursor_position(next_ord, None).ok_or_else(corrupt)?
            };
            out.push((key, row));
        }

        self.ordinal = final_ordinal;
        self.current_root = Some(final_root);
        Ok((out, has_more))
    }
}

fn build_position_aad(
    home_identity: HomeIdentity,
    commit_id: CommitId,
    query_digest: &[u8; 32],
    request_binding_digest: &[u8; 32],
) -> Vec<u8> {
    let mut aad = Vec::with_capacity(16 + 8 + 32 + 32);
    aad.extend_from_slice(&home_identity.bytes());
    aad.extend_from_slice(&commit_id.0.to_le_bytes());
    aad.extend_from_slice(query_digest);
    aad.extend_from_slice(request_binding_digest);
    aad
}

fn encode_query_cursor_position(
    ordinal: u64,
    sealed_position: Option<&[u8]>,
) -> Option<CanonicalCursorKey> {
    let extra = sealed_position.map_or(0, <[u8]>::len);
    let mut logical_key = Vec::with_capacity(8 + extra);
    logical_key.extend_from_slice(&ordinal.to_be_bytes());
    if let Some(bytes) = sealed_position {
        logical_key.extend_from_slice(bytes);
    }
    CanonicalCursorKey::after(PartitionId(0), CanonicalKeyDomain::Entity, logical_key)
}

fn decode_sealed_query_position(
    key: &CanonicalCursorKey,
    authority: &HistoricalCursorAuthority,
    aad: &[u8],
) -> Result<(u64, Option<EntityId>), HistoricalReadDenial> {
    match key {
        CanonicalCursorKey::Start => Ok((0, None)),
        CanonicalCursorKey::After {
            partition_id,
            domain,
            logical_key,
        } => {
            if *partition_id != 0
                || *domain != CanonicalKeyDomain::Entity
                || logical_key.len() != 8 + SEALED_QUERY_POSITION_BYTES
            {
                return Err(corrupt());
            }
            let prefix_ordinal = u64::from_be_bytes(logical_key[..8].try_into().expect("8 bytes"));
            if prefix_ordinal == 0 {
                return Err(corrupt());
            }
            let sealed = &logical_key[8..];
            let (opened_ordinal, root) = authority
                .open_query_cursor_position(sealed, aad)
                .ok_or_else(corrupt)?;
            if opened_ordinal != prefix_ordinal {
                return Err(corrupt());
            }
            Ok((opened_ordinal, Some(root)))
        }
    }
}

fn corrupt() -> HistoricalReadDenial {
    HistoricalReadDenial::CorruptStorage {
        subject: RelationalStorageSubject::Region(PartitionId(0)),
    }
}
