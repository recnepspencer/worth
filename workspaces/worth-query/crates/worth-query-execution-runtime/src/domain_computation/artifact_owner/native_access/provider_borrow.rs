use worth_foundational::facade::{
    AspectShape, CanonicalBigInt, CanonicalDate, CanonicalDecimal, CanonicalF32, CanonicalF64,
    CanonicalRational, CanonicalTime, CanonicalTimestamp, CanonicalTimestampTz, ContentRefId,
    EntityId, InternedString, ScalarAspectType, StructAspectValue,
};

// The variant inventory is shared. A field has a row count for Null,
// while a value represents a single present row with its original borrow.
macro_rules! provider_borrows {
    ($($variant:ident => $value:ty),+ $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub enum WorthQueryArtifactProviderFieldSlice<'a> {
            Null(usize),
            $($variant(&'a [$value]),)+
            Struct(&'a [StructAspectValue]),
        }

        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum WorthQueryArtifactProviderValueView<'a> {
            Null,
            $($variant(&'a $value),)+
            Struct(&'a StructAspectValue),
        }

        impl<'a> WorthQueryArtifactProviderFieldSlice<'a> {
            pub fn len(self) -> usize {
                match self {
                    Self::Null(len) => len,
                    $(Self::$variant(values) => values.len(),)+
                    Self::Struct(values) => values.len(),
                }
            }

            pub fn is_empty(self) -> bool {
                self.len() == 0
            }

            pub fn value(self, row: usize) -> Option<WorthQueryArtifactProviderValueView<'a>> {
                use WorthQueryArtifactProviderValueView as Value;

                Some(match self {
                    Self::Null(len) if row < len => Value::Null,
                    Self::Null(_) => return None,
                    $(Self::$variant(values) => Value::$variant(values.get(row)?),)+
                    Self::Struct(values) => Value::Struct(values.get(row)?),
                })
            }

            pub fn matches_scalar_family(self, family: ScalarAspectType) -> bool {
                matches!(
                    (self, family),
                    (Self::Null(_), ScalarAspectType::Null)
                        $(| (Self::$variant(_), ScalarAspectType::$variant))+
                )
            }

            pub fn is_struct(self) -> bool {
                matches!(self, Self::Struct(_))
            }
        }

        impl WorthQueryArtifactProviderValueView<'_> {
            pub fn matches_shape(self, shape: &AspectShape) -> bool {
                matches!(
                    (self, shape),
                    (Self::Null, AspectShape::Scalar(ScalarAspectType::Null))
                        $(| (Self::$variant(_), AspectShape::Scalar(ScalarAspectType::$variant)))+
                        | (Self::Struct(_), AspectShape::Struct(_))
                )
            }
        }
    };
}

provider_borrows! {
    Bool => bool,
    Int8 => i8,
    Int16 => i16,
    Int32 => i32,
    Int64 => i64,
    UInt8 => u8,
    UInt16 => u16,
    UInt32 => u32,
    UInt64 => u64,
    Float32 => CanonicalF32,
    Float64 => CanonicalF64,
    Decimal => CanonicalDecimal,
    BigInt => CanonicalBigInt,
    Rational => CanonicalRational,
    String => InternedString,
    Uuid => [u8; 16],
    Date => CanonicalDate,
    Time => CanonicalTime,
    Timestamp => CanonicalTimestamp,
    TimestampTz => CanonicalTimestampTz,
    EntityRef => EntityId,
    ContentRef => ContentRefId,
}

impl WorthQueryArtifactProviderFieldSlice<'_> {
    pub fn physical_bytes(self) -> usize {
        match self {
            Self::Null(_) => 0,
            Self::Bool(values) => std::mem::size_of_val(values),
            Self::Int8(values) => std::mem::size_of_val(values),
            Self::Int16(values) => std::mem::size_of_val(values),
            Self::Int32(values) => std::mem::size_of_val(values),
            Self::Int64(values) => std::mem::size_of_val(values),
            Self::UInt8(values) => std::mem::size_of_val(values),
            Self::UInt16(values) => std::mem::size_of_val(values),
            Self::UInt32(values) => std::mem::size_of_val(values),
            Self::UInt64(values) => std::mem::size_of_val(values),
            Self::Float32(values) => std::mem::size_of_val(values),
            Self::Float64(values) => std::mem::size_of_val(values),
            Self::Decimal(values) => nested_bytes(values, |value| value.0.capacity()),
            Self::BigInt(values) => nested_bytes(values, |value| value.0.capacity()),
            Self::Rational(values) => nested_bytes(values, |value| {
                value
                    .numerator
                    .0
                    .capacity()
                    .saturating_add(value.denominator.0.capacity())
            }),
            Self::String(values) => nested_bytes(values, |value| match value {
                InternedString::Stored(value) => {
                    let value = value.as_string();
                    value.capacity()
                }
                InternedString::Raw(value) => value.capacity(),
                InternedString::Symbol(_) => 0,
            }),
            Self::Uuid(values) => std::mem::size_of_val(values),
            Self::Date(values) => std::mem::size_of_val(values),
            Self::Time(values) => std::mem::size_of_val(values),
            Self::Timestamp(values) => std::mem::size_of_val(values),
            Self::TimestampTz(values) => std::mem::size_of_val(values),
            Self::EntityRef(values) => std::mem::size_of_val(values),
            Self::ContentRef(values) => std::mem::size_of_val(values),
            Self::Struct(values) => {
                nested_bytes(values, |value| value.owned_allocation_capacity_bytes())
            }
        }
    }
}

impl WorthQueryArtifactProviderValueView<'_> {
    pub fn physical_bytes(self) -> usize {
        match self {
            Self::Null => 0,
            Self::Bool(value) => std::mem::size_of_val(value),
            Self::Int8(value) => std::mem::size_of_val(value),
            Self::Int16(value) => std::mem::size_of_val(value),
            Self::Int32(value) => std::mem::size_of_val(value),
            Self::Int64(value) => std::mem::size_of_val(value),
            Self::UInt8(value) => std::mem::size_of_val(value),
            Self::UInt16(value) => std::mem::size_of_val(value),
            Self::UInt32(value) => std::mem::size_of_val(value),
            Self::UInt64(value) => std::mem::size_of_val(value),
            Self::Float32(value) => std::mem::size_of_val(value),
            Self::Float64(value) => std::mem::size_of_val(value),
            Self::Decimal(value) => std::mem::size_of_val(value).saturating_add(value.0.capacity()),
            Self::BigInt(value) => std::mem::size_of_val(value).saturating_add(value.0.capacity()),
            Self::Rational(value) => std::mem::size_of_val(value)
                .saturating_add(value.numerator.0.capacity())
                .saturating_add(value.denominator.0.capacity()),
            Self::String(value) => std::mem::size_of_val(value).saturating_add(match value {
                InternedString::Stored(value) => {
                    let value = value.as_string();
                    value.capacity()
                }
                InternedString::Raw(value) => value.capacity(),
                InternedString::Symbol(_) => 0,
            }),
            Self::Uuid(value) => std::mem::size_of_val(value),
            Self::Date(value) => std::mem::size_of_val(value),
            Self::Time(value) => std::mem::size_of_val(value),
            Self::Timestamp(value) => std::mem::size_of_val(value),
            Self::TimestampTz(value) => std::mem::size_of_val(value),
            Self::EntityRef(value) => std::mem::size_of_val(value),
            Self::ContentRef(value) => std::mem::size_of_val(value),
            Self::Struct(value) => {
                std::mem::size_of_val(value).saturating_add(value.owned_allocation_capacity_bytes())
            }
        }
    }
}

fn nested_bytes<T>(values: &[T], nested: impl Fn(&T) -> usize) -> usize {
    values
        .iter()
        .fold(std::mem::size_of_val(values), |total, value| {
            total.saturating_add(nested(value))
        })
}

mod court_doors_for_test {
    use super::*;

    impl<'a> WorthQueryArtifactProviderFieldSlice<'a> {
        #[doc(hidden)]
        pub fn physical_bytes_for_test(self) -> usize {
            Self::physical_bytes(self)
        }
    }

    impl WorthQueryArtifactProviderValueView<'_> {
        #[doc(hidden)]
        pub fn physical_bytes_for_test(self) -> usize {
            Self::physical_bytes(self)
        }
    }
}
