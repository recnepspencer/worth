use super::{source::DisclosedView, ProjectionLeaseSigner};
use ring::{digest, signature};
use serde::{Deserialize, Serialize};

const DOMAIN: &[u8] = b"worth.net.projection.cursor.v1\0";

/// Authenticates a peer-local sequence and the disclosed view at that point.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectionCursor {
    peer_seq: u64,
    digest: [u8; 32],
    signature: [[u8; 32]; 2],
}

impl ProjectionCursor {
    pub fn peer_seq(&self) -> u64 {
        self.peer_seq
    }

    pub fn digest(&self) -> &[u8; 32] {
        &self.digest
    }

    pub(super) fn issue(
        signer: &ProjectionLeaseSigner,
        scope: &[u8; 32],
        peer_seq: u64,
        rows: &DisclosedView,
    ) -> Self {
        let digest = digest_rows(rows);
        let signature = signer.sign_cursor(&message(scope, peer_seq, &digest));
        Self {
            peer_seq,
            digest,
            signature,
        }
    }

    pub(super) fn matches(
        &self,
        signer: &ProjectionLeaseSigner,
        scope: &[u8; 32],
        rows: &DisclosedView,
    ) -> bool {
        self.digest == digest_rows(rows)
            && signature::UnparsedPublicKey::new(&signature::ED25519, signer.public_key())
                .verify(
                    &message(scope, self.peer_seq, &self.digest),
                    self.signature.as_flattened(),
                )
                .is_ok()
    }
}

fn message(scope: &[u8; 32], peer_seq: u64, digest: &[u8; 32]) -> Vec<u8> {
    [
        DOMAIN,
        scope.as_slice(),
        peer_seq.to_be_bytes().as_slice(),
        digest.as_slice(),
    ]
    .concat()
}

fn digest_rows(rows: &DisclosedView) -> [u8; 32] {
    let mut hash = digest::Context::new(&digest::SHA256);
    for (key, row) in rows {
        for field in [key.as_bytes(), row.json().as_bytes()] {
            hash.update(&(field.len() as u64).to_be_bytes());
            hash.update(field);
        }
    }
    hash.finish()
        .as_ref()
        .try_into()
        .expect("SHA-256 digest length")
}
