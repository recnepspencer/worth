//! Compact ordered lookup retaining the text's actual immutable byte owner.
use super::StoredSymbolText;
use std::{borrow::Borrow, cmp::Ordering};
use worth_execution::ExecutionImmutableBytes;

#[derive(Clone, Debug)]
pub struct SymbolTextLookupKey {
    bytes: ExecutionImmutableBytes,
}
// The dictionary's recursive nodes carry a byte handle, never a second text carrier.
const _: () =
    assert!(std::mem::size_of::<SymbolTextLookupKey>().div_ceil(std::mem::size_of::<usize>()) <= 2);

impl SymbolTextLookupKey {
    pub fn from_owned(text: StoredSymbolText) -> Self {
        Self { bytes: text.bytes }
    }
    pub fn from_text(text: &StoredSymbolText) -> Self {
        Self::from_owned(text.clone())
    }
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(self.bytes.bytes())
            .expect("lookup keys are built only from UTF-8 StoredSymbolText")
    }
    pub fn is_managed(&self) -> bool {
        !self.bytes.is_external_backing()
    }
    /// The same custody, sharing the bytes.
    pub fn retained_text(&self) -> StoredSymbolText {
        StoredSymbolText {
            bytes: self.bytes.clone(),
        }
    }
}
impl Borrow<str> for SymbolTextLookupKey {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}
impl PartialEq for SymbolTextLookupKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Eq for SymbolTextLookupKey {}
impl PartialOrd for SymbolTextLookupKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for SymbolTextLookupKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}
