//! Immutable evaluation values.
//!
//! A value carries no type of its own: the admitted program and the operand
//! schema supply it, and binding checks every operand value against its
//! declared slot type before evaluation reads it. Composite parts are shared,
//! so a retained snapshot is never copied wholesale.

use std::cmp::Ordering;
use std::sync::Arc;
mod date;
mod logical_size;

use crate::error::{Detail, Error, ExpressionResult};
use crate::width::u32_to_usize;
use worth_value::{CanonicalF32, CanonicalF64, Decimal};

/// An immutable expression value.
///
/// Floats are finite with zero normalized to positive zero, decimals are
/// normalized, and map entries are held in canonical key order, so equal
/// values have equal representations.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExpressionValue(pub(crate) Repr);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Repr {
    Bool(bool),
    Integer(i128),
    Float32(u32),
    Float64(u64),
    Decimal {
        coefficient: i128,
        scale: u8,
    },
    String(Arc<str>),
    Bytes(Arc<[u8]>),
    Id(Arc<[u8]>),
    Enum(u32),
    /// Canonical SI magnitude bits.
    Quantity(u64),
    /// Little-endian limbs; bits at and above `width` are zero.
    Bits {
        width: u32,
        limbs: Arc<[u64]>,
    },
    /// Bitplanes `(value, unknown)`: 0=(0,0), 1=(1,0), X=(0,1), Z=(1,1).
    Logic4 {
        width: u32,
        value: Arc<[u64]>,
        unknown: Arc<[u64]>,
    },
    None,
    Some(Arc<ExpressionValue>),
    List(Arc<Composite>),
    /// Items alternate key and value, in canonical key order.
    Map(Arc<Composite>),
    /// Field values in schema order.
    Record(Arc<Composite>),
    /// `[key, value]`, as `entries(map)` yields.
    Entry(Arc<Composite>),
    /// Days from the Unix epoch.
    Date(i32),
}

/// Shared parts plus their logical size, computed once at construction.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) struct Composite {
    pub(crate) items: Box<[ExpressionValue]>,
    pub(crate) bytes: u64,
}

impl Composite {
    pub(crate) fn new(items: Vec<ExpressionValue>) -> Arc<Self> {
        let bytes = items
            .iter()
            .fold(8_u64, |sum, item| sum.saturating_add(item.logical_bytes()));
        Arc::new(Self {
            items: items.into_boxed_slice(),
            bytes,
        })
    }
}

fn invalid(reason: &'static str) -> Error {
    Error::new(Detail::InvalidValue(reason))
}

impl ExpressionValue {
    pub fn bool(value: bool) -> Self {
        Self(Repr::Bool(value))
    }

    /// An integer; binding checks it against the declared width.
    pub fn integer(value: i128) -> Self {
        Self(Repr::Integer(value))
    }

    /// Denies NaN and infinities; negative zero becomes positive zero.
    pub fn float32(value: CanonicalF32) -> ExpressionResult<Self> {
        let value = value.to_f32();
        if value.is_finite() {
            Ok(Self(Repr::Float32((value + 0.0).to_bits())))
        } else {
            Err(invalid("Float32 values are finite"))
        }
    }

    /// Denies NaN and infinities; negative zero becomes positive zero.
    pub fn float64(value: CanonicalF64) -> ExpressionResult<Self> {
        Self::finite_f64(value.to_f64())
            .map(|bits| Self(Repr::Float64(bits)))
            .ok_or_else(|| invalid("Float64 values are finite"))
    }

    /// A quantity from its canonical SI magnitude.
    pub fn quantity(magnitude: CanonicalF64) -> ExpressionResult<Self> {
        Self::finite_f64(magnitude.to_f64())
            .map(|bits| Self(Repr::Quantity(bits)))
            .ok_or_else(|| invalid("quantity magnitudes are finite"))
    }

    fn finite_f64(value: f64) -> Option<u64> {
        value.is_finite().then(|| (value + 0.0).to_bits())
    }

    pub fn decimal(value: Decimal) -> Self {
        Self(Repr::Decimal {
            coefficient: value.coefficient(),
            scale: value.scale(),
        })
    }

    pub fn string(value: impl Into<Arc<str>>) -> Self {
        Self(Repr::String(value.into()))
    }

    pub fn bytes(value: impl Into<Arc<[u8]>>) -> Self {
        Self(Repr::Bytes(value.into()))
    }

    /// An opaque nominal ID. It is never convertible to authority.
    pub fn id(value: impl Into<Arc<[u8]>>) -> Self {
        Self(Repr::Id(value.into()))
    }

    /// The enum variant at `index` in declaration order.
    pub fn variant(index: u32) -> Self {
        Self(Repr::Enum(index))
    }

    /// Little-endian limbs; bits at and above `width` must be zero.
    pub fn bits(width: u32, limbs: Vec<u64>) -> ExpressionResult<Self> {
        check_planes(width, &limbs)?;
        Ok(Self(Repr::Bits {
            width,
            limbs: limbs.into(),
        }))
    }

    /// Bitplanes `(value, unknown)`: 0=(0,0), 1=(1,0), X=(0,1), Z=(1,1).
    pub fn logic4(width: u32, value: Vec<u64>, unknown: Vec<u64>) -> ExpressionResult<Self> {
        check_planes(width, &value)?;
        check_planes(width, &unknown)?;
        Ok(Self(Repr::Logic4 {
            width,
            value: value.into(),
            unknown: unknown.into(),
        }))
    }

    pub fn none() -> Self {
        Self(Repr::None)
    }

    pub fn some(value: Self) -> Self {
        Self(Repr::Some(Arc::new(value)))
    }

    pub fn list(items: Vec<Self>) -> Self {
        Self(Repr::List(Composite::new(items)))
    }

    /// Field values in schema order.
    pub fn record(fields: Vec<Self>) -> Self {
        Self(Repr::Record(Composite::new(fields)))
    }

    /// Sorts entries into canonical key order; duplicate keys deny.
    pub fn map(mut entries: Vec<(Self, Self)>) -> ExpressionResult<Self> {
        entries.sort_by(|(a, _), (b, _)| key_order(a, b));
        if entries
            .windows(2)
            .any(|pair| matches!(pair, [(a, _), (b, _)] if key_order(a, b) == Ordering::Equal))
        {
            return Err(invalid("map keys are unique"));
        }
        let items = entries.into_iter().flat_map(|(key, value)| [key, value]);
        Ok(Self(Repr::Map(Composite::new(items.collect()))))
    }

    pub(crate) fn entry(key: Self, value: Self) -> Self {
        Self(Repr::Entry(Composite::new(vec![key, value])))
    }

    pub fn as_bool(&self) -> Option<bool> {
        let Repr::Bool(value) = self.0 else {
            return None;
        };
        Some(value)
    }

    pub fn as_integer(&self) -> Option<i128> {
        let Repr::Integer(value) = self.0 else {
            return None;
        };
        Some(value)
    }

    pub fn as_f32(&self) -> Option<f32> {
        let Repr::Float32(bits) = self.0 else {
            return None;
        };
        Some(f32::from_bits(bits))
    }

    pub fn as_f64(&self) -> Option<f64> {
        let Repr::Float64(bits) = self.0 else {
            return None;
        };
        Some(f64::from_bits(bits))
    }

    /// The canonical SI magnitude of a quantity.
    pub fn as_quantity(&self) -> Option<f64> {
        let Repr::Quantity(bits) = self.0 else {
            return None;
        };
        Some(f64::from_bits(bits))
    }

    pub fn as_decimal(&self) -> Option<Decimal> {
        let Repr::Decimal { coefficient, scale } = self.0 else {
            return None;
        };
        Decimal::new(coefficient, scale).ok()
    }

    pub fn as_str(&self) -> Option<&str> {
        let Repr::String(text) = &self.0 else {
            return None;
        };
        Some(text)
    }

    /// The bytes of a Bytes or ID value.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        let (Repr::Bytes(bytes) | Repr::Id(bytes)) = &self.0 else {
            return None;
        };
        Some(bytes)
    }

    pub fn as_variant(&self) -> Option<u32> {
        let Repr::Enum(index) = self.0 else {
            return None;
        };
        Some(index)
    }

    /// `Some(None)` for an absent option, `Some(Some(value))` for a present one.
    pub fn as_option(&self) -> Option<Option<&Self>> {
        if let Repr::Some(inner) = &self.0 {
            Some(Some(inner))
        } else {
            matches!(self.0, Repr::None).then_some(None)
        }
    }

    /// List elements, record fields, or an entry's key and value.
    pub fn items(&self) -> Option<&[Self]> {
        let (Repr::List(parts) | Repr::Record(parts) | Repr::Entry(parts)) = &self.0 else {
            return None;
        };
        Some(&parts.items)
    }

    /// Record fields only; lists and entries are not records.
    pub fn record_fields(&self) -> Option<&[Self]> {
        let Repr::Record(parts) = &self.0 else {
            return None;
        };
        Some(&parts.items)
    }
    /// Map entries in canonical key order.
    pub fn map_entries(&self) -> Option<impl ExactSizeIterator<Item = (&Self, &Self)>> {
        let Repr::Map(parts) = &self.0 else {
            return None;
        };
        let (pairs, _) = parts.items.as_chunks::<2>();
        Some(pairs.iter().map(|[key, value]| (key, value)))
    }

    /// `(width, limbs)` of a Bits value.
    pub fn as_bits(&self) -> Option<(u32, &[u64])> {
        let Repr::Bits { width, limbs } = &self.0 else {
            return None;
        };
        Some((*width, limbs))
    }

    /// `(width, value plane, unknown plane)` of a Logic4 value.
    pub fn as_logic4(&self) -> Option<(u32, &[u64], &[u64])> {
        let Repr::Logic4 {
            width,
            value,
            unknown,
        } = &self.0
        else {
            return None;
        };
        Some((*width, value, unknown))
    }
}

/// Planes hold exactly `ceil(width / 64)` limbs with no bits past `width`.
fn check_planes(width: u32, limbs: &[u64]) -> ExpressionResult<()> {
    let expected = u32_to_usize(width).div_ceil(64);
    let clean = match (width % 64, limbs.last()) {
        (0, _) | (_, None) => true,
        (used, Some(top)) => top >> used == 0,
    };
    if width == 0 || limbs.len() != expected || !clean {
        Err(invalid("bus planes must match the declared width"))
    } else {
        Ok(())
    }
}

/// Canonical map key order: numeric for integers, unsigned bytewise for
/// String and ID keys. Keys of different kinds order by kind, so the order
/// is total over every value a key can hold.
pub(crate) fn key_order(a: &ExpressionValue, b: &ExpressionValue) -> Ordering {
    let rank = |value: &ExpressionValue| match value.0 {
        Repr::Integer(_) => 0,
        Repr::String(_) => 1,
        Repr::Id(_) => 2,
        Repr::Bool(_)
        | Repr::Float32(_)
        | Repr::Float64(_)
        | Repr::Decimal { .. }
        | Repr::Bytes(_)
        | Repr::Enum(_)
        | Repr::Quantity(_)
        | Repr::Bits { .. }
        | Repr::Logic4 { .. }
        | Repr::None
        | Repr::Some(_)
        | Repr::List(_)
        | Repr::Map(_)
        | Repr::Record(_)
        | Repr::Entry(_)
        | Repr::Date(_) => 3,
    };
    match (&a.0, &b.0) {
        (Repr::Integer(a), Repr::Integer(b)) => a.cmp(b),
        (Repr::String(a), Repr::String(b)) => a.as_bytes().cmp(b.as_bytes()),
        (Repr::Id(a), Repr::Id(b)) => a.cmp(b),
        _ => rank(a).cmp(&rank(b)),
    }
}
