//! Publishing the revocation watermark: per-entry expiring revocations signed
//! into bounded pages of the identity home's [`RevocationWatermark`] query,
//! streamed over `worth-net` within its 16 KiB frame cap and driven by a
//! declared `Draft::schedule` + commit trigger.
use super::{
    keys::{KeyCustody, Unsealed},
    ledger::Chain,
    program::{Identity, IdentityStore},
    records::{
        AllWatermarks, Counter, GovCounter, GovRevocationEntry, KeyRing, ReconcileStanding,
        RevocationEntry, RevocationWatermark, SigningKey, Watermark, SIGNED_DELTA_BYTES,
    },
    IdentityHome,
};
use crate::{
    federation::{PrincipalCutoff, RevocationDelta, SignedRevocationDelta},
    Error, KeyId,
};
use std::time::Duration;
use worth_net::{ProjectionStream, WorthNetServer};
use worth_query_decl::lowering::{Reads, Writes};
use worth_query_decl::{InlineBytes, ScopeKey, Timestamp};
use worth_query_host::{Draft, Run, TickSpan};
use worth_query_ops::{
    DriverOutcome, HomeWorker, HomeWorkerBuilder, MissedTicks, OpsDraftAdvancedExt,
    ReconcileOutcome, RecordKey, Temporal,
};

/// Every publish, heartbeats included, adds one; a restore re-applies the
/// count, so an epoch is never signed twice.
const PUBLISHES: Chain<'static> = Chain::new("worth.sso.watermark", b"");
/// Where the watermark rows live; a service workload may read them.
pub(crate) const WATERMARK_SCOPE: ScopeKey = ScopeKey::DEFAULT;
/// Declared periodic heartbeat schedule name (every `PUBLISH_INTERVAL`).
pub(crate) const WATERMARK_HEARTBEAT: &[u8] = b"worth.sso.watermark.heartbeat";
/// Declared commit-triggered immediate publish schedule name.
pub(crate) const WATERMARK_TRIGGER: &[u8] = b"worth.sso.watermark.trigger";
/// Page scan batch size when collecting live revocation entries.
const SCAN_BATCH: usize = 256;
/// Conservative payload byte budget per signed page so each signed delta
/// (including the 3,373-byte hybrid signature + key lists) stays well below
/// [`SIGNED_DELTA_BYTES`] (12 KiB) and `worth-net`'s 16 KiB frame cap.
const PAGE_ENTRY_BUDGET: usize = 7 * 1024;

/// Heartbeat interval as a `TickSpan` derived from `PUBLISH_INTERVAL`.
pub(crate) fn heartbeat_temporal() -> Temporal {
    let period = TickSpan::from_duration_ceil(crate::PUBLISH_INTERVAL).unwrap_or(TickSpan::ONE);
    Temporal::Interval {
        period,
        missed: MissedTicks::CollapseToOne,
    }
}

/// The stream an App Home's `WorthNetClient<Identity>` subscribes to for
/// page 0 of [`RevocationWatermark`].
pub fn watermark_stream() -> ProjectionStream<RevocationWatermark> {
    watermark_page_stream(0)
}

/// The stream an App Home subscribes to for `page` of a multi-page
/// [`RevocationWatermark`] epoch.
pub fn watermark_page_stream(page: u32) -> ProjectionStream<RevocationWatermark> {
    ProjectionStream::new(i64::from(page).to_be_bytes().to_vec())
}

/// Deterministic worker driving the identity home's scheduled watermark
/// publishing, durable SCIM standing reconciliation effects, and record
/// expiry maintenance.
pub struct IdentityWorker(HomeWorker<'static, IdentityStore>);

impl IdentityWorker {
    /// Runs one bounded turn and returns the number of graph starts serviced.
    pub fn step(&mut self) -> Result<usize, Error> {
        Ok(self.0.step()?)
    }

    /// The earliest instant the worker next needs to run, if any.
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.0.wake_deadline()
    }

    /// How long from `now` until the next scheduled wake, if any.
    pub fn wake_in(&self, now: Timestamp) -> Option<Duration> {
        self.0.wake_in(now)
    }
}

fn push_revocation_entry(
    entry_bytes: &[u8],
    sign_outs: u64,
    families: &mut Vec<[u8; 16]>,
    cutoffs: &mut Vec<PrincipalCutoff>,
) {
    match entry_bytes.split_first() {
        Some((&b'f', rest)) if rest.len() == 16 => {
            if let Ok(id) = <[u8; 16]>::try_from(rest) {
                families.push(id);
            }
        }
        Some((&b'p', principal)) => {
            cutoffs.push(PrincipalCutoff {
                principal_key: principal.into(),
                sign_outs,
            });
        }
        _ => {}
    }
}

/// Collects all live expiring action & governance revocation entries in `w`
/// as of `cutoff` so expiry filtering and signed `issued_at` share one
/// consistent timestamp.
fn collect_entries<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    cutoff: Timestamp,
) -> Result<(Vec<[u8; 16]>, Vec<PrincipalCutoff>), Error>
where
    A: Reads<RevocationEntry> + Reads<GovRevocationEntry>,
{
    let mut families = Vec::new();
    let mut cutoffs = Vec::new();
    let mut after: Option<RecordKey> = None;
    loop {
        let page =
            w.scan_records::<RevocationEntry>(b"", after.as_ref(), SCAN_BATCH, Some(cutoff))?;
        for (_, row) in page.items {
            push_revocation_entry(
                row.entry.as_bytes(),
                row.sign_outs,
                &mut families,
                &mut cutoffs,
            );
        }
        match page.next {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    let mut after_gov: Option<RecordKey> = None;
    loop {
        let page = w.scan_records::<GovRevocationEntry>(
            b"",
            after_gov.as_ref(),
            SCAN_BATCH,
            Some(cutoff),
        )?;
        for (_, row) in page.items {
            push_revocation_entry(
                row.entry.as_bytes(),
                row.sign_outs,
                &mut families,
                &mut cutoffs,
            );
        }
        match page.next {
            Some(cursor) => after_gov = Some(cursor),
            None => break,
        }
    }
    Ok((families, cutoffs))
}

fn pack_pages(
    families: Vec<[u8; 16]>,
    cutoffs: Vec<PrincipalCutoff>,
    keys_overhead: usize,
) -> Vec<(Vec<[u8; 16]>, Vec<PrincipalCutoff>)> {
    let budget = PAGE_ENTRY_BUDGET.saturating_sub(keys_overhead).max(512);
    let mut pages: Vec<(Vec<[u8; 16]>, Vec<PrincipalCutoff>)> = Vec::new();
    let (mut cur_f, mut cur_c, mut used) = (Vec::new(), Vec::new(), 0usize);
    for id in families {
        let cost = 18;
        if !cur_f.is_empty() && used + cost > budget {
            pages.push((std::mem::take(&mut cur_f), std::mem::take(&mut cur_c)));
            used = 0;
        }
        cur_f.push(id);
        used += cost;
    }
    for cutoff in cutoffs {
        let cost = 16 + cutoff.principal_key.len();
        if (!cur_f.is_empty() || !cur_c.is_empty()) && used + cost > budget {
            pages.push((std::mem::take(&mut cur_f), std::mem::take(&mut cur_c)));
            used = 0;
        }
        cur_c.push(cutoff);
        used += cost;
    }
    if pages.is_empty() || !cur_f.is_empty() || !cur_c.is_empty() {
        pages.push((cur_f, cur_c));
    }
    pages
}

/// Signs and publishes all watermark pages inside an active action draft.
pub(super) fn publish_in<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    unsealed: &Unsealed,
    now: Timestamp,
) -> Result<Vec<SignedRevocationDelta>, Error>
where
    A: Reads<KeyRing>
        + Reads<SigningKey>
        + Reads<RevocationEntry>
        + Reads<GovRevocationEntry>
        + Reads<Counter>
        + Reads<GovCounter>
        + Reads<Watermark>
        + Writes<Counter>
        + Writes<Watermark>,
{
    let keys = unsealed.keys(w)?;
    let (families, cutoffs) = collect_entries(w, now)?;
    let active_kids: Vec<KeyId> = keys.verifying.keys().copied().collect();
    let retired_kids: Vec<KeyId> = keys.retired.iter().copied().collect();
    let keys_overhead = (active_kids.len() + retired_kids.len()) * 36;
    let chunks = pack_pages(families, cutoffs, keys_overhead);
    let page_count = u32::try_from(chunks.len()).map_err(|_| Error::WindowFull)?;
    let epoch = PUBLISHES.bump_action(w)?;
    let epoch_i64 = i64::try_from(epoch).map_err(|_| Error::WindowFull)?;
    let mut signed_pages = Vec::with_capacity(chunks.len());
    for (idx, (revoked_families, deactivated_principals)) in chunks.into_iter().enumerate() {
        let page = u32::try_from(idx).map_err(|_| Error::WindowFull)?;
        let delta = RevocationDelta {
            epoch,
            page,
            page_count,
            revoked_families,
            deactivated_principals,
            active_kids: active_kids.clone(),
            retired_kids: retired_kids.clone(),
            issued_at: now,
        };
        let signed = delta.sign(&keys.active)?;
        if signed.as_bytes().len() > SIGNED_DELTA_BYTES {
            return Err(Error::WindowFull);
        }
        signed_pages.push(signed);
    }
    w.in_scope(WATERMARK_SCOPE);
    for row in w.query(AllWatermarks)?.into_rows() {
        w.delete(row.id()?)?;
    }
    for (idx, signed) in signed_pages.iter().enumerate() {
        let page = i64::try_from(idx).map_err(|_| Error::WindowFull)?;
        w.insert(Watermark {
            epoch: epoch_i64,
            page,
            page_count: i64::from(page_count),
            delta: InlineBytes::new(signed.as_bytes())?,
        })?;
    }
    Ok(signed_pages)
}

fn host_err(error: Error) -> worth_query_host::Error {
    worth_query_host::Error::effect_handler(error.to_string())
}

/// Scheduled & callable action publishing the identity home's signed revocation watermark.
#[worth_query_host::action(
    name = "worth.sso.publish_watermark",
    reads(
        KeyRing,
        SigningKey,
        RevocationEntry,
        GovRevocationEntry,
        GovCounter
    ),
    writes(Counter, Watermark),
    schedule,
    with = KeyCustody
)]
pub(crate) fn publish_watermark(
    w: &mut Draft<'_, IdentityStore, PublishWatermark>,
    custody: &KeyCustody,
) -> Result<Vec<SignedRevocationDelta>, worth_query_host::Error> {
    let now = w.now()?;
    let unsealed = Unsealed::new(custody.clone());
    publish_in(w, &unsealed, now).map_err(host_err)
}

impl IdentityHome {
    /// Signs every live revocation with the keys this home trusts and retired,
    /// publishes all bounded watermark pages, and returns every signed page.
    pub fn publish_watermark_pages(&self) -> Result<Vec<SignedRevocationDelta>, Error> {
        Ok(self
            .session()?
            .act(Run::fresh(PublishWatermark {}))?
            .executed()?
            .0)
    }

    /// Signs and publishes the latest revocation watermark (spanning multiple
    /// bounded pages when needed) and returns its first signed page.
    pub fn publish_watermark(&self) -> Result<SignedRevocationDelta, Error> {
        let pages = self.publish_watermark_pages()?;
        pages.into_iter().next().ok_or(Error::InvalidConfig)
    }

    /// Builds the home worker driving periodic + commit-triggered watermark
    /// publishing, durable SCIM standing reconciliation effects, and record
    /// expiry maintenance.
    pub fn worker(&self) -> Result<IdentityWorker, Error> {
        self.worker_with_errors(|_| {})
    }

    /// As [`Self::worker`], forwarding non-fatal worker errors to `on_error`.
    pub fn worker_with_errors(
        &self,
        on_error: impl Fn(&worth_query_host::Error) + Send + Sync + 'static,
    ) -> Result<IdentityWorker, Error> {
        let for_effect = self.clone();
        let for_probe = self.clone();
        let worker = HomeWorkerBuilder::new(&self.0.home)
            .on_schedule::<PublishWatermark>()
            .on_effect::<ReconcileStanding>(move |_, _| match for_effect.reconcile_bound_apps() {
                Ok(()) => Ok(DriverOutcome::Completed),
                Err(_) => Ok(DriverOutcome::Uncertain),
            })
            .on_reconcile::<ReconcileStanding>(move |_, _| match for_probe.reconcile_bound_apps() {
                Ok(()) => Ok(ReconcileOutcome::Confirmed),
                Err(_) => Ok(ReconcileOutcome::StillUncertain),
            })
            .on_error(on_error)
            .build()?;
        Ok(IdentityWorker(worker))
    }

    /// Drives pending/uncertain `ReconcileStanding` effects through the
    /// home worker right after commit; failures stay durable for restart.
    pub(super) fn drive_standing_reconciliation(&self) {
        if let Ok(mut worker) = self.worker() {
            for _ in 0..4 {
                match worker.step() {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }
    }

    /// The identity home's `worth-net` service: a PQ-mTLS peer is the
    /// workload whose registered certificate it presents, and it may
    /// follow [`RevocationWatermark`] (any page) when that workload is a
    /// [`WorkloadKind::Service`](crate::WorkloadKind::Service).
    pub fn net_server(
        &self,
        identity: worth_net::Identity,
        seed: [u8; 32],
        capacity: usize,
    ) -> Result<WorthNetServer<Identity>, Error> {
        let home = self.clone();
        let refused = |_| Error::InvalidConfig;
        let map = move |der: &[u8]| home.workload_for_certificate(der);
        let mut server = WorthNetServer::new(self.0.face.clone(), identity, map, seed, capacity)
            .map_err(refused)?;
        let logins = self.revocations().clone();
        server.judge_logins(move |caller, now| {
            (caller.session_id).is_some_and(|login| logins.is_active(&login, now))
        });
        server
            .register(|params| {
                if params.is_empty() {
                    Some(RevocationWatermark { page: 0 })
                } else if let Ok(raw) = <[u8; 8]>::try_from(params) {
                    let page = i64::from_be_bytes(raw);
                    (page >= 0).then_some(RevocationWatermark { page })
                } else {
                    None
                }
            })
            .map_err(refused)?;
        Ok(server)
    }
}
