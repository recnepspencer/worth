use worth_foundational::Sha256Digest;

pub(crate) trait CanonicalHashSink {
    fn write(&mut self, value: &[u8]);

    fn observe_text_field(&mut self) {}
}

impl CanonicalHashSink for Sha256Digest {
    fn write(&mut self, value: &[u8]) {
        self.update(value);
    }
}

#[derive(Default)]
pub(crate) struct CanonicalHashWorkCounter {
    bytes: u64,
    text_fields: u64,
}

impl CanonicalHashWorkCounter {
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub const fn text_fields(&self) -> u64 {
        self.text_fields
    }
}

impl CanonicalHashSink for CanonicalHashWorkCounter {
    fn write(&mut self, value: &[u8]) {
        self.bytes = self
            .bytes
            .saturating_add(u64::try_from(value.len()).unwrap_or(u64::MAX));
    }

    fn observe_text_field(&mut self) {
        self.text_fields = self.text_fields.saturating_add(1);
    }
}

/// Adds one tagged text field to a canonical identity without reserving any
/// characters from the caller's vocabulary.
pub(crate) fn hash_text_field(hasher: &mut impl CanonicalHashSink, tag: &str, value: &str) {
    hasher.observe_text_field();
    hash_bytes(hasher, tag.as_bytes());
    hash_bytes(hasher, value.as_bytes());
}

fn hash_bytes(hasher: &mut impl CanonicalHashSink, value: &[u8]) {
    let length = u64::try_from(value.len()).expect("canonical identity field length fits u64");
    hasher.write(&length.to_le_bytes());
    hasher.write(value);
}
