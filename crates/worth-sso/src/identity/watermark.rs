//! Publishing the revocation watermark: the window signed into the one row
//! of the identity home's [`RevocationWatermark`] query, which App Homes
//! follow over `worth-net`.
use super::{
    ledger::{Chain, EPOCH},
    program::Identity,
    records::{RevocationWatermark, Watermark, SIGNED_DELTA_BYTES},
    window::Window,
    IdentityHome,
};
use crate::{
    federation::{PrincipalCutoff, RevocationDelta, SignedRevocationDelta, PUBLISH_INTERVAL},
    Error, KeyId,
};
use worth_net::{ProjectionStream, WorthNetServer};
use worth_query_decl::InlineBytes;
use worth_query_host::{ScopeKey, Timestamp};

/// Every publish, heartbeats included, adds one; a restore re-applies the
/// count, so an epoch is never signed twice.
const PUBLISHES: Chain<'static> = Chain::new("worth.sso.watermark", b"");
/// Where the watermark row lives; a service workload may read it.
pub(crate) const WATERMARK_SCOPE: ScopeKey = ScopeKey::DEFAULT;

/// The stream an App Home's `WorthNetClient<Identity>` subscribes to.
pub fn watermark_stream() -> ProjectionStream<RevocationWatermark> {
    ProjectionStream::new(Vec::new())
}

impl IdentityHome {
    /// Signs every revocation whose tokens may still be live, with the
    /// keys it trusts and retired, under the next epoch, and publishes it
    /// as the watermark row. Call it at [`next_publish_at`](Self::next_publish_at).
    ///
    /// Refused with [`Error::WindowFull`] when the delta would not fit one
    /// frame; App Homes then fail closed once their copy is stale.
    pub fn publish_watermark(&self) -> Result<SignedRevocationDelta, Error> {
        self.act(|w| {
            // Read in the attempt, so a key change committed meanwhile runs
            // it again: the keys signed here are the keys stored.
            let keys = self.0.unsealed.keys(w)?;
            let now = self.now()?;
            let mut window = Window::settled(w, now)?;
            let delta = RevocationDelta {
                epoch: PUBLISHES.bump(w)?,
                revoked_families: window.families.iter().map(|e| e.family).collect(),
                deactivated_principals: (window.principals.iter())
                    .map(|e| PrincipalCutoff {
                        principal_key: e.principal.as_bytes().into(),
                        sign_outs: e.sign_outs,
                    })
                    .collect(),
                active_kids: keys.verifying.keys().copied().collect(),
                retired_kids: keys.retired.iter().copied().collect(),
                issued_at: now,
            };
            let signed = delta.sign(&keys.active)?;
            if signed.as_bytes().len() > SIGNED_DELTA_BYTES {
                return Err(Error::WindowFull);
            }
            window.published_epoch = EPOCH.count(w)?;
            window.published_retired = retired(&delta.retired_kids);
            window.published_at = Some(now);
            window.write(w)?;
            w.in_scope(WATERMARK_SCOPE);
            for row in w.query(RevocationWatermark)?.into_rows() {
                w.delete(row.id()?)?;
            }
            w.insert(Watermark {
                epoch: i64::try_from(delta.epoch).map_err(|_| Error::WindowFull)?,
                delta: InlineBytes::new(signed.as_bytes())?,
            })?;
            Ok(signed)
        })
    }

    /// When the watermark should next be published: now, if a family or a
    /// subject's sessions ended or a signing key retired since the last
    /// one, else a heartbeat [`PUBLISH_INTERVAL`] after it.
    pub fn next_publish_at(&self) -> Result<Timestamp, Error> {
        let mut session = self.session()?;
        let window = Window::read(&mut session)?;
        let now = self.now()?;
        let kids: Vec<KeyId> = (self.0.unsealed.keys(&mut session)?.retired)
            .into_iter()
            .collect();
        let retired_unchanged = retired(&kids) == window.published_retired;
        match window.published_at {
            Some(at)
                if retired_unchanged && EPOCH.count(&mut session)? == window.published_epoch =>
            {
                at.checked_add_whole_micros(PUBLISH_INTERVAL)
                    .map_err(|_| Error::SessionRefused)
            }
            _ => Ok(now),
        }
    }

    /// The identity home's `worth-net` service: a PQ-mTLS peer is the
    /// workload whose registered certificate it presents, and it may
    /// follow [`RevocationWatermark`] when that workload is a
    /// [`WorkloadKind::Service`](crate::WorkloadKind::Service). `seed` signs its resume leases; keep one
    /// per service.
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
        (server.register(|params| params.is_empty().then_some(RevocationWatermark)))
            .map_err(refused)?;
        Ok(server)
    }
}

/// A count of retired keys, as the window records it.
fn retired(kids: &[KeyId]) -> u64 {
    u64::try_from(kids.len()).unwrap_or(u64::MAX)
}
