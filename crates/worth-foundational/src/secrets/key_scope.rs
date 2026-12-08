use serde::{Deserialize, Serialize};

/// A logical application key scope that a provider resolves to its own keys.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct KmsScopeName(String);

impl KmsScopeName {
    pub fn new(name: impl Into<String>) -> Option<Self> {
        Self::try_from(name.into()).ok()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn retained_bytes(&self) -> usize {
        self.0.capacity()
    }
}

impl TryFrom<String> for KmsScopeName {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.is_empty() || name.contains(char::is_whitespace) || name.contains('\0') {
            return Err("a key scope must be nonempty and contain neither whitespace nor NUL");
        }
        Ok(Self(name))
    }
}

impl From<KmsScopeName> for String {
    fn from(scope: KmsScopeName) -> Self {
        scope.0
    }
}

/// Provider key revision within one logical scope.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct KeyVersion(u32);

impl KeyVersion {
    pub const fn new(version: u32) -> Self {
        Self(version)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}
