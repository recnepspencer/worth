use crate::{Derivation, Domain, HomeId, Stamp};

/// Frozen scope shared by the base and each original, admitted WAL payload.
#[derive(Clone, Copy)]
pub struct AuditStream {
    home: HomeId,
    lineage: [u8; 32],
    release: [u8; 32],
}

impl AuditStream {
    pub fn new(home: HomeId, lineage: [u8; 32], release: [u8; 32]) -> Self {
        Self {
            home,
            lineage,
            release,
        }
    }

    fn scope(self, domain: Domain) -> Derivation {
        Derivation::new(domain)
            .fixed(&self.home.to_bytes())
            .fixed(&self.lineage)
            .fixed(&self.release)
    }

    pub fn start(self, enrollment_base_digest: [u8; 32], base_lsn: u64) -> [u8; 32] {
        self.scope(Domain::AuditStart)
            .fixed(&enrollment_base_digest)
            .u64(base_lsn)
            .finish()
    }

    pub fn link(
        self,
        previous: [u8; 32],
        stamp: Stamp,
        kind: u8,
        original_payload: &[u8],
    ) -> [u8; 32] {
        let body = self
            .scope(Domain::AuditRecord)
            .u64(stamp.seq().get())
            .fixed(&stamp.epoch().get().to_le_bytes())
            .fixed(&[kind])
            .framed(original_payload)
            .finish();
        Derivation::new(Domain::AuditLink)
            .fixed(&previous)
            .fixed(&body)
            .finish()
    }
}
