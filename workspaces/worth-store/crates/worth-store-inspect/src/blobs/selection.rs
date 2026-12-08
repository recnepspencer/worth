use std::fmt;

use worth_store_physical_format::BlobGenerationPublicationV1;

#[derive(Debug, Default)]
pub struct BlobSelection {
    namespace: Option<String>,
    prefix: Option<String>,
}

#[derive(Debug)]
pub struct InvalidBlobSelection;

impl fmt::Display for InvalidBlobSelection {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("namespace must be a 64-digit scope digest and prefix must be at most 32 hexadecimal digits")
    }
}

impl std::error::Error for InvalidBlobSelection {}

impl BlobSelection {
    pub fn new(
        namespace: Option<&str>,
        prefix: Option<&str>,
    ) -> Result<Self, InvalidBlobSelection> {
        let is_hex = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit());
        if namespace.is_some_and(|value| value.len() != 64 || !is_hex(value))
            || prefix.is_some_and(|value| value.len() > 32 || !is_hex(value))
        {
            return Err(InvalidBlobSelection);
        }
        Ok(Self {
            namespace: namespace.map(str::to_ascii_lowercase),
            prefix: prefix.map(str::to_ascii_lowercase),
        })
    }

    pub(super) fn matches(&self, publication: BlobGenerationPublicationV1) -> bool {
        self.namespace
            .as_ref()
            .is_none_or(|namespace| *namespace == hex(&publication.key_scope()))
            && self
                .prefix
                .as_ref()
                .is_none_or(|prefix| hex(&publication.object()).starts_with(prefix))
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}
