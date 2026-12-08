//! The persisted preferences for a vault attachment.
use worth_query_decl::facade::WorthBinaryValue;
use worth_query_host::facade::historical_cursor::KnownProjectedHeapBytes;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "vault.attachment_preferences", max_bytes = 128)]
pub enum AttachmentPreferences {
    #[worth_binary(tag = 3)]
    Retain { labels: Vec<String>, urgent: bool },
    #[worth_binary(tag = 7)]
    Discard,
}

impl KnownProjectedHeapBytes for AttachmentPreferences {
    fn known_heap_bytes(&self) -> usize {
        match self {
            Self::Retain { labels, .. } => labels.known_heap_bytes(),
            Self::Discard => 0,
        }
    }
}
