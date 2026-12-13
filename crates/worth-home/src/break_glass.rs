//! Audited emergency elevation ("break glass"). A principal holding
//! [`Ability::BreakGlass`] on a branch may grant itself rights for a short,
//! bounded time, giving a reason. The emergency grant and an audit record
//! of who elevated, to what, until when and why land in one commit on that
//! branch. The audit record enters the effect ledger already delivered, so
//! no undo or revert rewinds past the commit that holds it, and the grant is
//! a home row no branch movement takes back. An elevation reaches no other
//! branch and grants no right whose effect outlasts it. The grant lapses on
//! the home's authority clock, which never steps back (a checkpoint carries
//! it across a reopen), so a clock set back after expiry never restores the
//! elevation.

use std::time::Duration;

use worth_authz::{Ability, Audience, Authorizer, Decision, Grant, GrantTarget, PurposeId, Rights};
use worth_id::{BranchId, Derivation, Domain, EntityId, SystemTable};
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Timestamp};

use super::publish::Receipt;
use super::Home;
use crate::Error;
use worth_relational::EffectRecord;
use worth_relational::{rights_masks, rights_of};
use worth_relational::{EffectIntent, EffectPayload, AUDIT_DESTINATION};

/// The longest an emergency elevation may last.
pub const MAX_BREAK_GLASS_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// The longest reason an elevation may record, in bytes.
pub const MAX_BREAK_GLASS_REASON: usize = 1024;
/// The audit operation an elevation records.
const ELEVATE: u64 = 1;

/// Abilities no elevation grants, since what each does outlasts it: a
/// protection, an approval, a fork, a deletion or a further elevation
/// stays after the elevation lapses.
fn never_elevated() -> Rights {
    Rights::of(&[
        Ability::BreakGlass,
        Ability::Protect,
        Ability::Approve,
        Ability::Fork,
        Ability::Delete,
    ])
}

/// Refuses a request reaching past its branch or its time: a target that
/// is another branch, a right [`never_elevated`], or a time not positive or
/// longer than [`MAX_BREAK_GLASS_TTL`]; answers the time in micros.
fn confined(request: &BreakGlassRequest) -> Result<i64, Error> {
    if matches!(request.target, GrantTarget::Branch(target) if target != request.branch) {
        return Err(Error::BreakGlass(
            "an elevation targets no branch but the one it is broken on",
        ));
    }
    if !request.rights.intersect(never_elevated()).is_empty() {
        return Err(Error::BreakGlass(
            "an elevation never grants break glass, protect, approve or fork",
        ));
    }
    ttl_micros(request.ttl)
}

/// Why a principal broke glass: non-empty, and at most
/// [`MAX_BREAK_GLASS_REASON`] bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BreakGlassReason(String);

impl BreakGlassReason {
    pub fn new(reason: impl Into<String>) -> Result<Self, Error> {
        let reason = reason.into();
        match (
            reason.trim().is_empty(),
            reason.len() > MAX_BREAK_GLASS_REASON,
        ) {
            (true, _) => Err(Error::BreakGlass("an elevation must give a reason")),
            (false, true) => Err(Error::BreakGlass("an elevation's reason is too long")),
            (false, false) => Ok(Self(reason)),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One request to elevate `principal` to `rights` on `target` while it
/// acts on `branch`, for `ttl` (strictly positive, at most
/// [`MAX_BREAK_GLASS_TTL`]), optionally only while it reads for `purpose`.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BreakGlassRequest {
    pub principal: EntityId,
    pub branch: BranchId,
    pub target: GrantTarget,
    pub rights: Rights,
    pub purpose: Option<PurposeId>,
    pub ttl: Duration,
    pub reason: BreakGlassReason,
}

/// An elevation's audit record, as the effect ledger holds it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BreakGlassAudit {
    pub principal: EntityId,
    pub grant: EntityId,
    pub branch: BranchId,
    pub rights: Rights,
    pub activated: Timestamp,
    pub expires: Timestamp,
    pub reason: String,
}

/// `(principal, (grant, (branch, ((builtin, custom), (activated, (expires, reason))))))`.
type AuditWire = (
    EntityId,
    (
        EntityId,
        (u64, ((u64, u64), (Timestamp, (Timestamp, String)))),
    ),
);

impl BreakGlassAudit {
    /// The elevation `record` audits, or `None` for any other effect.
    /// A malformed elevation is corruption, never an absent audit.
    pub fn of(record: &EffectRecord) -> Result<Option<Self>, Error> {
        Self::read(record.intent())
    }

    /// [`of`](Self::of) for an intent as it was logged.
    pub(crate) fn read(intent: &EffectIntent) -> Result<Option<Self>, Error> {
        if intent.destination != AUDIT_DESTINATION || intent.operation != ELEVATE {
            return Ok(None);
        }
        let EffectPayload::Inline(bytes) = &intent.payload else {
            return Err(Error::Corrupt("break-glass payload"));
        };
        let wire: AuditWire = decode_admitted(bytes.as_bytes(), DecodeBudget::STORED)
            .map_err(|_| Error::Corrupt("break-glass audit"))?;
        let (principal, (grant, (branch, ((builtin, custom), (activated, (expires, reason)))))) =
            wire;
        Ok(Some(Self {
            principal,
            grant,
            branch: BranchId::new(branch),
            rights: rights_of(builtin, custom)?,
            activated,
            expires,
            reason,
        }))
    }

    fn intent(&self) -> Result<EffectIntent, Error> {
        let wire: AuditWire = (
            self.principal,
            (
                self.grant,
                (
                    self.branch.get(),
                    (
                        rights_masks(self.rights),
                        (self.activated, (self.expires, self.reason.clone())),
                    ),
                ),
            ),
        );
        let bytes = encode_column(&wire)?.into_vec();
        Ok(EffectIntent {
            destination: AUDIT_DESTINATION,
            operation: ELEVATE,
            payload: EffectPayload::Inline(InlineBytes::try_new(bytes)?),
        })
    }
}

/// The emergency grant an elevation installs, and the commit auditing it.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct Elevation {
    pub grant: Grant,
    pub receipt: Receipt,
}

fn ttl_micros(ttl: Duration) -> Result<i64, Error> {
    match (ttl.is_zero(), ttl > MAX_BREAK_GLASS_TTL) {
        (true, _) => Err(Error::BreakGlass("an elevation must last a positive time")),
        (false, true) => Err(Error::BreakGlass("an elevation may last at most a day")),
        (false, false) => {
            i64::try_from(ttl.as_micros()).map_err(|_| Error::BreakGlass("elevation too long"))
        }
    }
}

impl Home {
    /// Elevates `request.principal` as `request` asks, refused unless it
    /// is an active principal holding [`Ability::BreakGlass`] on the
    /// branch, gives a reason, asks for a bounded, positive time and stays
    /// [confined](confined) to the branch and to rights that lapse. The
    /// grant and its audit record land in one commit or not at all; the
    /// facts deciding it are fenced, so a revocation racing it refuses it.
    pub fn activate_break_glass(&self, request: &BreakGlassRequest) -> Result<Elevation, Error> {
        let ttl = confined(request)?;
        let activated = self.now()?;
        let expires = Timestamp::from_unix_micros(
            (activated.unix_micros())
                .checked_add(ttl)
                .ok_or(Error::BreakGlass("elevation too long"))?,
        );
        let (principal, branch) = (request.principal, request.branch);
        // Not bound to the principal: breaking glass is decided on its own
        // ability below, not on commit rights it may not hold; the audit
        // record names who elevated.
        let mut tx = self.begin(branch, None)?;
        let policy = tx.schema().policy().clone();
        let audience = Audience::new(principal, branch, activated);
        tx.fence_group_access(audience)?;
        tx.retain_boundary(Some(expires));
        let decided = tx.with_facts(|facts| {
            Authorizer::new(facts, &policy)
                .access(audience)
                .map(|access| access.check_branch(Ability::BreakGlass, branch))
        })??;
        if let Decision::Denied(_) = decided {
            return Err(Error::Authz(worth_authz::Error::MissingRight {
                principal,
                ability: Ability::BreakGlass,
                target: GrantTarget::Branch(branch),
            }));
        }
        // Every field of the request and the transaction's own distinction
        // name the grant, so two elevations never share a row.
        let (builtin, custom) = rights_masks(request.rights);
        // Each variable-length field is length-framed, so no two requests
        // spell one key.
        let slot = Derivation::new(Domain::Grant)
            .fixed(&principal.to_le_bytes())
            .fixed(&branch.get().to_le_bytes())
            .fixed(&activated.unix_micros().to_le_bytes())
            .framed(&tx.distinction())
            .fixed(&builtin.to_le_bytes())
            .fixed(&custom.to_le_bytes())
            .framed(request.target.to_string().as_bytes())
            .u64(request.purpose.map_or(u64::MAX, |p| u64::from(p.get())))
            .framed(request.reason.as_str().as_bytes())
            .slot();
        let id = EntityId::new(SystemTable::EmergencyGrants.table(), slot, 0);
        let mut grant = Grant::allow(id, principal, request.rights, request.target)
            .starting_at(activated)
            .expiring_at(expires)
            .emergency(branch);
        if let Some(purpose) = request.purpose {
            grant = grant.for_purpose(purpose);
        }
        let audit = BreakGlassAudit {
            principal,
            grant: id,
            branch,
            rights: request.rights,
            activated,
            expires,
            reason: request.reason.as_str().to_owned(),
        };
        tx.grant(&grant)?;
        tx.audit(audit.intent()?);
        let receipt = self.commit(tx).into_result()?;
        Ok(Elevation { grant, receipt })
    }
}
