//! External trust lives here. Neither the Home nor the archive signs anything.
use crate::Error;
use aws_lc_rs::signature::{UnparsedPublicKey, ED25519};
use std::collections::BTreeMap;
use std::io::Read;
use worth_query_decl::lowering::Value;
use worth_query_host::{BranchId, CommitId};
use worth_query_ops::{
    AuditEvent, AuditPublication, AuditSigner, InstalledRelease, PrefixReport, RecordedAccount,
    RecoveryLimits, SignedAnchor,
};
use worth_store::{AuditPackage, VerifiedChain};

type Digest = [u8; 32];

/// Construct from independent custody. Absence and explicit withdrawal both refuse.
#[derive(Default)]
pub struct TrustedAuditPolicy {
    bindings: BTreeMap<AuditSigner, Option<Digest>>,
}

impl TrustedAuditPolicy {
    pub fn pin(&mut self, signer: AuditSigner, public_key: Digest) -> Result<(), Error> {
        if self
            .bindings
            .get(&signer)
            .is_some_and(|p| *p != Some(public_key))
        {
            return Err(Error::Audit(
                "conflicting or withdrawn binding",
                crate::AuditLocation::Package,
            ));
        }
        self.bindings.insert(signer, Some(public_key));
        Ok(())
    }

    pub fn withdraw(&mut self, signer: AuditSigner) {
        self.bindings.insert(signer, None);
    }

    fn key(&self, signer: AuditSigner, serial: u64) -> Result<Digest, Error> {
        self.bindings
            .get(&signer)
            .copied()
            .flatten()
            .ok_or(Error::Audit(
                "untrusted binding",
                crate::AuditLocation::Anchor(serial),
            ))
    }

    fn endorsements(
        &self,
        anchors: &[SignedAnchor],
        expected: ExpectedInterval,
    ) -> Result<Vec<(u64, AuditSigner)>, Error> {
        let mut transitions = Vec::new();
        let mut issued = BTreeMap::<Digest, (&SignedAnchor, Option<AuditSigner>)>::new();
        let mut previous: Option<&SignedAnchor> = None;
        for signed in anchors {
            let request = &signed.request;
            let serial = request.serial();
            let predecessor = request.predecessor();
            if let Some(&(original, prior)) = issued.get(&predecessor) {
                if signed == original {
                    continue;
                }
                self.check(signed, prior)?;
                return Err(Error::Audit(
                    "competing successor",
                    crate::AuditLocation::Anchor(serial),
                ));
            }
            let prior = previous.map(|p| &p.request);
            if predecessor != prior.map_or([0; 32], |p| p.id())
                || serial
                    != u64::try_from(issued.len()).map_err(|_| {
                        Error::Audit("anchor count", crate::AuditLocation::Anchor(serial))
                    })?
            {
                return Err(Error::Audit(
                    "broken predecessor",
                    crate::AuditLocation::Anchor(serial),
                ));
            }
            if self.check(signed, prior.map(|p| p.signer()))? {
                transitions.push((serial, request.signer()));
            }
            if prior.is_none() && request.id() != expected.enrollment {
                return Err(Error::Audit(
                    "unexpected enrollment",
                    crate::AuditLocation::Package,
                ));
            }
            issued.insert(predecessor, (signed, prior.map(|p| p.signer())));
            previous = Some(signed);
        }
        let terminal = &previous
            .ok_or(Error::Audit(
                "unsigned interval",
                crate::AuditLocation::Package,
            ))?
            .request;
        if terminal.id() != expected.terminal || terminal.end_lsn() != expected.last_lsn {
            return Err(Error::Audit(
                "unexpected terminal",
                crate::AuditLocation::Anchor(terminal.serial()),
            ));
        }
        Ok(transitions)
    }

    fn check(&self, signed: &SignedAnchor, prior: Option<AuditSigner>) -> Result<bool, Error> {
        let request = &signed.request;
        let serial = request.serial();
        let signer = request.signer();
        let incoming = self.key(signer, serial)?;
        let mut signatures = signed.signatures.iter();
        let verify = |key, signature: Option<&[u8; 64]>| {
            let sig = signature.ok_or(Error::Audit(
                "missing endorsement",
                crate::AuditLocation::Anchor(serial),
            ))?;
            UnparsedPublicKey::new(&ED25519, key)
                .verify(&request.id(), sig)
                .map_err(|_| {
                    Error::Audit("invalid endorsement", crate::AuditLocation::Anchor(serial))
                })
        };
        let mut rotated = false;
        if let Some(old) = prior {
            let outgoing = self.key(old, serial)?;
            rotated = old.key_id != signer.key_id;
            if rotated == (incoming == outgoing) {
                return Err(Error::Audit(
                    "inconsistent signer identity",
                    crate::AuditLocation::Anchor(serial),
                ));
            }
            if rotated {
                verify(outgoing, signatures.next())?;
            }
        }
        verify(incoming, signatures.next())?;
        if signatures.next().is_some() {
            return Err(Error::Audit(
                "extra endorsement",
                crate::AuditLocation::Anchor(serial),
            ));
        }
        Ok(rotated)
    }
}

// v2-guard: plain-data
#[derive(Clone, Copy)]
pub struct ExpectedInterval {
    pub enrollment: Digest,
    pub terminal: Digest,
    pub base_lsn: u64,
    pub last_lsn: u64,
}

pub struct AuditVerifier {
    policy: TrustedAuditPolicy,
    limits: RecoveryLimits,
}

impl AuditVerifier {
    pub fn new(policy: TrustedAuditPolicy, limits: RecoveryLimits) -> Self {
        Self { policy, limits }
    }

    pub fn verify(
        &self,
        input: &mut impl Read,
        expected: ExpectedInterval,
    ) -> Result<VerifiedHistory, Error> {
        let package = AuditPackage::read(input, self.limits).map_err(|error| {
            if let worth_store::Error::Corrupt { name, offset, .. } = error
                && name == "audit range"
            {
                return Error::Audit(
                    "invalid audit range",
                    crate::AuditLocation::Range { after: offset },
                );
            }
            Error::Audit(
                "invalid or incomplete package",
                crate::AuditLocation::Package,
            )
        })?;
        self.admit(package, expected)
    }

    fn admit(
        &self,
        package: AuditPackage,
        expected: ExpectedInterval,
    ) -> Result<VerifiedHistory, Error> {
        let transitions = self.policy.endorsements(package.anchors(), expected)?;
        let chain = package.into_chain().map_err(|error| {
            let at = if let worth_store::Error::Corrupt { offset, .. } = error {
                crate::AuditLocation::Anchor(offset)
            } else {
                crate::AuditLocation::Package
            };
            Error::Audit("anchor does not cover archive", at)
        })?;
        if chain.base().receipt().cut.through != expected.base_lsn {
            return Err(Error::Audit(
                "unexpected start",
                crate::AuditLocation::Package,
            ));
        }
        let publications = worth_query_ops::audit_publications(&chain).map_err(|(lsn, _)| {
            Error::Audit("invalid WAL evidence", crate::AuditLocation::Record(lsn))
        })?;
        let mut summary = AuditSummary {
            expected,
            transitions,
            unattributed: 0,
            included_writes: 0,
            replay: None,
        };
        for record in &publications {
            summary.unattributed +=
                u64::from(matches!(record.account, RecordedAccount::Unattributed));
            summary.included_writes += record.writes.len();
        }
        Ok(VerifiedHistory {
            summary,
            publications,
            chain,
            limits: self.limits,
        })
    }
}

pub struct AuditSummary {
    expected: ExpectedInterval,
    transitions: Vec<(u64, AuditSigner)>,
    unattributed: u64,
    included_writes: usize,
    replay: Option<PrefixReport>,
}

impl AuditSummary {
    pub fn interval(&self) -> ExpectedInterval {
        self.expected
    }
    pub fn base_lsn(&self) -> u64 {
        self.expected.base_lsn
    }
    pub fn last_lsn(&self) -> u64 {
        self.expected.last_lsn
    }
    pub fn publications(&self) -> u64 {
        self.last_lsn() - self.base_lsn()
    }
    pub fn unattributed_publications(&self) -> u64 {
        self.unattributed
    }
    pub fn signer_transitions(&self) -> &[(u64, AuditSigner)] {
        &self.transitions
    }
    pub fn included_writes(&self) -> usize {
        self.included_writes
    }
    pub fn semantic_replay(&self) -> Option<&PrefixReport> {
        self.replay.as_ref()
    }
}

pub struct VerifiedHistory {
    summary: AuditSummary,
    publications: Vec<AuditPublication>,
    chain: VerifiedChain,
    limits: RecoveryLimits,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvidenceCoverage {
    Included,
    EvidenceUnavailable,
}

/// The caller supplies the application's trusted interpretation of a recorded
/// cell, including its declared scope and any producer and policy fields.
// v2-guard: plain-data
#[derive(Eq, PartialEq)]
pub struct GateEvidence {
    pub target: BranchId,
    pub source_head: CommitId,
    /// Independently expected merge bases, compared with the application's
    /// recorded evidence. The landing delta does not list merge bases.
    pub bases: Vec<CommitId>,
    pub scope: Vec<u8>,
    pub producer: Option<Vec<u8>>,
    pub policy_version: Option<u64>,
}

impl VerifiedHistory {
    pub fn summary(&self) -> &AuditSummary {
        &self.summary
    }
    pub fn records(&self) -> &[AuditPublication] {
        &self.publications
    }
    pub fn original_payload(&self, lsn: u64) -> Option<&[u8]> {
        let index = lsn.checked_sub(self.summary.base_lsn())?.checked_sub(1)?;
        Some(
            self.chain
                .records()
                .get(usize::try_from(index).ok()?)?
                .payload(),
        )
    }
    pub fn replay<P>(&mut self, release: &InstalledRelease<P>) -> Result<(), Error> {
        self.summary.replay = None;
        self.summary.replay = Some(worth_query_ops::inspect_audit(
            &self.chain,
            self.summary.last_lsn(),
            release,
            self.limits,
        )?);
        Ok(())
    }

    fn evidence_cell(&self, landing: u64, key: &[u8], expected: &GateEvidence) -> Option<&[Value]> {
        let count = usize::try_from(landing.checked_sub(self.summary.base_lsn())?).ok()?;
        let through = self.publications.get(..count)?;
        let movement = through.last()?;
        if movement.target != Some(expected.target)
            || movement.source_head != Some(expected.source_head)
        {
            return None;
        }
        // Moving a head replaces the branch view without logging its rows.
        // Earlier Home writes still apply, even across such a move.
        let mut branch_known = true;
        for p in through.iter().rev() {
            let target = p.target == Some(expected.target);
            if target
                && matches!(
                    p.event,
                    AuditEvent::Undo | AuditEvent::Redo | AuditEvent::FastForward
                )
            {
                branch_known = false;
            }
            if let Some(write) = p
                .writes
                .iter()
                .rev()
                .find(|w| (w.home || (target && branch_known)) && w.key == key)
            {
                return write.after.as_deref();
            }
        }
        None
    }

    /// Checks the landing's target and source head, then the decoded cell
    /// against the entire expected claim. Branch evidence must be written
    /// after the target's last undo, redo or fast-forward. Home rows persist
    /// across those moves. Never authenticates a producer or runs package code.
    pub fn gate_evidence(
        &self,
        landing: u64,
        key: &[u8],
        expected: &GateEvidence,
        decode: impl FnOnce(&[Value]) -> Option<GateEvidence>,
    ) -> EvidenceCoverage {
        let found = self.evidence_cell(landing, key, expected).and_then(decode);
        if found.as_ref() == Some(expected) {
            EvidenceCoverage::Included
        } else {
            EvidenceCoverage::EvidenceUnavailable
        }
    }
}
