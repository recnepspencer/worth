//! Evaluate a reading over its installed Signal dependency order.
use super::{
    DisclosureScopeKey, InputDependencyDigest, InstalledSignalReading, OverlayEntryKey,
    OverlayInputDependency, SchemaVersionDigest,
};
use std::sync::Arc;
use worth_foundational_identities::facade::CanonicalDigestId;

/// The data a node is allowed to consume. Source nodes see their authorized
/// input. Other nodes see only the outputs of their declared dependencies.
pub enum SignalReadingInputs<'a> {
    Source(&'a [u8]),
    Derived(&'a [&'a [u8]]),
}

struct ReadingValue {
    key: OverlayEntryKey,
    bytes: Arc<[u8]>,
    digest: CanonicalDigestId,
    shared: bool,
}

/// The scoped results of one reading over a selected branch. A comparison
/// holds the target's immutable results while deriving the child overlay.
pub struct SignalReadingOverlay {
    values: Vec<ReadingValue>,
    recomputed: usize,
    shared: usize,
}

impl SignalReadingOverlay {
    pub fn root(&self) -> &[u8] {
        &self
            .values
            .last()
            .expect("the installed reading has an output")
            .bytes
    }

    pub const fn recomputed(&self) -> usize {
        self.recomputed
    }

    pub const fn shared(&self) -> usize {
        self.shared
    }

    /// Only branch-owned results need directory storage. An overlay does
    /// not copy any of the target's unchanged entries into the child page.
    pub fn local_entries(&self) -> impl Iterator<Item = (OverlayEntryKey, &[u8])> {
        self.values
            .iter()
            .filter_map(|value| (!value.shared).then_some((value.key, &*value.bytes)))
    }
}

impl InstalledSignalReading {
    pub fn evaluate_overlay<E>(
        &self,
        scope: DisclosureScopeKey,
        schema: SchemaVersionDigest,
        basis: Option<&SignalReadingOverlay>,
        mut source: impl FnMut(usize) -> Result<Vec<u8>, E>,
        mut keep: impl FnMut(OverlayEntryKey) -> Result<Option<Arc<[u8]>>, E>,
        mut compute: impl FnMut(usize, SignalReadingInputs<'_>) -> Result<Vec<u8>, E>,
    ) -> Result<SignalReadingOverlay, E> {
        let mut values: Vec<ReadingValue> = Vec::with_capacity(self.nodes().len());
        let mut work = (0, 0);
        for (ordinal, (&node_id, &dependencies)) in
            self.nodes().iter().zip(self.dependencies()).enumerate()
        {
            let source = dependencies
                .is_empty()
                .then(|| source(ordinal))
                .transpose()?;
            let inputs = source.as_deref();
            let digests = match inputs {
                Some(input) => vec![OverlayInputDependency::Branched(digest(input))],
                None => dependencies
                    .iter()
                    .map(|&dependency| OverlayInputDependency::Branched(values[dependency].digest))
                    .collect(),
            };
            let key = OverlayEntryKey {
                node_id,
                input_dependency_digest: InputDependencyDigest::from_inputs(&digests)
                    .expect("a persistent reading has only authored inputs"),
                disclosure_scope_key: scope,
                schema_version_digest: schema,
            };
            let inherited = basis
                .and_then(|basis| basis.values.get(ordinal))
                .filter(|entry| entry.key == key);
            let (bytes, digest, shared) = if let Some(entry) = inherited {
                work.1 += 1;
                (entry.bytes.clone(), entry.digest, true)
            } else {
                let bytes = match keep(key)? {
                    Some(value) => value,
                    None => {
                        let decoded_dependencies;
                        let input = match inputs {
                            Some(input) => SignalReadingInputs::Source(input),
                            None => {
                                decoded_dependencies = dependencies
                                    .iter()
                                    .map(|&index| values[index].bytes.as_ref())
                                    .collect::<Vec<_>>();
                                SignalReadingInputs::Derived(&decoded_dependencies)
                            }
                        };
                        let value = compute(ordinal, input)?;
                        work.0 += 1;
                        Arc::from(value)
                    }
                };
                let digest = digest(&bytes);
                (bytes, digest, false)
            };
            values.push(ReadingValue {
                key,
                bytes,
                digest,
                shared,
            });
        }
        Ok(SignalReadingOverlay {
            values,
            recomputed: work.0,
            shared: work.1,
        })
    }
}

fn digest(value: &[u8]) -> CanonicalDigestId {
    let mut digest = worth_foundational::Sha256Digest::default();
    digest.update(value);
    CanonicalDigestId::new(digest.finish())
}
