//! Compile-time bounds for the field grammar of a binary column.

use super::InlineBytes;

#[derive(Clone, Copy)]
pub struct BinaryColumnShape {
    pub minimum: usize,
    fixed: Option<usize>,
}

impl BinaryColumnShape {
    pub const EMPTY: Self = Self::fixed(0);

    pub const fn fixed(width: usize) -> Self {
        Self {
            minimum: width,
            fixed: Some(width),
        }
    }

    pub const fn variable(minimum: usize) -> Self {
        Self {
            minimum,
            fixed: None,
        }
    }

    pub const fn then(self, field: Self) -> Self {
        let minimum = super::super::worth_binary_checked_wire_bytes(self.minimum, field.minimum);
        match (self.fixed, field.fixed) {
            (Some(_), Some(_)) => Self::fixed(minimum),
            _ => Self::variable(minimum),
        }
    }

    pub const fn or(self, variant: Self) -> Self {
        let minimum = if self.minimum < variant.minimum {
            self.minimum
        } else {
            variant.minimum
        };
        match (self.fixed, variant.fixed) {
            (Some(a), Some(b)) if a == b => Self::fixed(minimum),
            _ => Self::variable(minimum),
        }
    }

    pub const fn repeated(self, count: usize) -> Self {
        let Some(minimum) = self.minimum.checked_mul(count) else {
            panic!("WorthBinaryValue array wire size overflows usize");
        };
        assert!(
            minimum <= InlineBytes::MAXIMUM_LENGTH,
            "WorthBinaryValue array exceeds InlineBytes"
        );
        if count == 0 || self.fixed.is_some() {
            Self::fixed(minimum)
        } else {
            Self::variable(minimum)
        }
    }

    pub const fn counted(self) -> Self {
        assert!(
            self.minimum > 0,
            "WorthBinaryValue collection elements must consume at least one wire byte"
        );
        Self::variable(4)
    }

    pub const fn optional(self) -> Self {
        assert!(
            self.minimum <= InlineBytes::MAXIMUM_LENGTH,
            "WorthBinaryValue option payload exceeds InlineBytes"
        );
        if matches!(self.fixed, Some(0)) {
            Self::fixed(1)
        } else {
            Self::variable(1)
        }
    }

    pub const fn maximum(self, declared: Option<usize>) -> usize {
        match (self.fixed, declared) {
            (Some(width), None) => width,
            (_, Some(bound)) => {
                assert!(
                    bound >= self.minimum,
                    "WorthBinaryValue max_bytes is smaller than the minimum wire size"
                );
                assert!(
                    bound <= InlineBytes::MAXIMUM_LENGTH,
                    "WorthBinaryValue max_bytes exceeds InlineBytes"
                );
                if let Some(width) = self.fixed {
                    width
                } else {
                    bound
                }
            }
            (None, None) => {
                panic!("variable-length WorthBinaryValue requires #[worth_binary(max_bytes = N)]")
            }
        }
    }
}
