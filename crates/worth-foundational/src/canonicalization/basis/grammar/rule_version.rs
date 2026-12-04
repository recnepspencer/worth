use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanonicalizationRuleVersion(Cow<'static, str>);

impl CanonicalizationRuleVersion {
    pub fn owned_retained_bytes(&self) -> usize {
        match &self.0 {
            Cow::Borrowed(_) => 0,
            Cow::Owned(value) => value.capacity(),
        }
    }

    pub fn new(value: impl Into<String>) -> Option<Self> {
        Self::validate(Cow::Owned(value.into()))
    }

    pub fn from_static(value: &'static str) -> Option<Self> {
        Self::validate(Cow::Borrowed(value))
    }

    fn validate(value: Cow<'static, str>) -> Option<Self> {
        if value.is_empty() || value.trim() != value || value.chars().any(char::is_whitespace) {
            None
        } else {
            Some(Self(value))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
