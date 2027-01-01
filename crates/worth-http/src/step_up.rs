//! What a refused reveal tells its caller to authenticate afresh for.
use worth_id::encode_hex;
use worth_query_host::{GrantTarget, IntentDigest};

/// The step-up a request needs: one intent over the subjects it covers.
/// A route that demands one answers `401` with
/// `WWW-Authenticate: WorthStepUp intent="<hex>", coverage="<hex>"`, so the
/// caller's authenticator can sign exactly this request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepUpChallenge {
    intent: IntentDigest,
    /// Ascending and distinct, as a proof carries them.
    coverage: Vec<GrantTarget>,
}

impl StepUpChallenge {
    pub fn new(intent: IntentDigest, coverage: impl IntoIterator<Item = GrantTarget>) -> Self {
        let mut coverage: Vec<_> = coverage.into_iter().collect();
        coverage.sort_unstable();
        coverage.dedup();
        Self { intent, coverage }
    }

    pub fn coverage(&self) -> &[GrantTarget] {
        &self.coverage
    }

    pub fn intent(&self) -> IntentDigest {
        self.intent
    }

    /// The canonical bytes of `coverage`, ascending and distinct: per
    /// subject a tag (`0` entity, `1` scope, `2` branch) and its
    /// little-endian id.
    pub fn canonical_coverage(coverage: &[GrantTarget]) -> Vec<u8> {
        let mut sorted = coverage.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut bytes = Vec::new();
        for target in sorted {
            match target {
                GrantTarget::Entity(id) => {
                    bytes.push(0);
                    bytes.extend_from_slice(&id.to_le_bytes());
                }
                GrantTarget::Scope(scope) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&scope.get().to_le_bytes());
                }
                GrantTarget::Branch(branch) => {
                    bytes.push(2);
                    bytes.extend_from_slice(&branch.get().to_le_bytes());
                }
            }
        }
        bytes
    }

    /// The `WWW-Authenticate` value naming this challenge.
    pub fn header_value(&self) -> String {
        let coverage = Self::canonical_coverage(&self.coverage);
        format!(
            "WorthStepUp intent=\"{}\", coverage=\"{}\"",
            encode_hex(self.intent.as_bytes()),
            encode_hex(&coverage)
        )
    }
}
