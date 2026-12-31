//! Typed index probes and their lowered engine representation.

use worth_value::{OrderedKey, Value};

use crate::field::{FieldType, SpatialBox};
use crate::Error;

/// A lowered probe of a declared ordered, postings, interval or spatial index.
#[derive(Clone, Debug)]
pub enum RawIndexProbe {
    /// Rows posted under this key.
    Exact(Value),
    /// Rows posted under every key.
    All(Vec<Value>),
    /// Rows posted under any key.
    Any(Vec<Value>),
    /// Rows posted under a key in `low..=high`.
    Range(Value, Value),
    /// All visible rows tied at the greatest ordered key below `key`
    /// (or equal if inclusive), in entity order.
    Predecessor {
        key: Vec<Value>,
        inclusive: bool,
        lower: Option<Vec<Value>>,
    },
    /// All visible ties at the least key above `key` (or equal if
    /// inclusive), in entity order.
    Successor {
        key: Vec<Value>,
        inclusive: bool,
        upper: Option<Vec<Value>>,
    },
    /// Rows of an interval index whose interval holds the point.
    Stab(Value),
    /// Rows of a spatial index whose box shares a point with this encoded
    /// `SpatialBox`.
    Overlaps(Value),
    /// Equality key and encoded box for a partitioned spatial index.
    OverlapsIn(Value, Value),
}

impl RawIndexProbe {
    /// Strict predecessor with no lower bound within the selected partition.
    pub fn pred(key: impl Into<Vec<Value>>) -> Self {
        Self::Predecessor {
            key: key.into(),
            inclusive: false,
            lower: None,
        }
    }

    /// Strict successor with no upper bound within the selected partition.
    pub fn succ(key: impl Into<Vec<Value>>) -> Self {
        Self::Successor {
            key: key.into(),
            inclusive: false,
            upper: None,
        }
    }

    /// Rows in one equality partition whose box meets `area`.
    pub fn overlapping_in<const D: usize>(
        partition: impl FieldType + Eq,
        area: SpatialBox<D>,
    ) -> Result<Self, Error> {
        Ok(Self::OverlapsIn(
            partition.to_value()?,
            FieldType::to_value(area)?,
        ))
    }

    /// Rows of a spatial index whose box meets `area`.
    pub fn overlapping<const D: usize>(area: SpatialBox<D>) -> Result<Self, Error> {
        Ok(Self::Overlaps(FieldType::to_value(area)?))
    }
}

/// An uninhabited probe type for indexes (such as BM25) that are searched
/// with `search`, never probed with `probe`.
#[derive(Clone, Debug)]
pub enum NoProbe {}

/// A type admitted as an ordered, interval, or spatial-partition index key.
/// Raw `BoundedString<N>`, `InlineBytes<N>`, and `Label<N>` are excluded;
/// wrap validated domain strings or bytes in `#[derive(WorthScalar)]` instead.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as an index key",
    label = "raw `BoundedString<N>`, `InlineBytes<N>`, and `Label<N>` are not index keys",
    note = "wrap validated domain strings or bytes in `#[derive(WorthScalar)]`, or use integers, dates, timestamps, enums, `EntityRef<T>`, `NamedRef<S>`, or `Principal`"
)]
// v2-guard: law-trait
pub trait KeyDomain: Sized {}

macro_rules! key_domain_scalars {
    ($($ty:ty),* $(,)?) => {$(
        impl KeyDomain for $ty {}
    )*};
}

key_domain_scalars!(
    bool,
    i8,
    i16,
    i32,
    i64,
    u8,
    u16,
    u32,
    u64,
    worth_value::CivilDate,
    worth_value::Timestamp,
    worth_value::PersistentNameId,
    worth_id::Stamp,
);

/// A single key or composite tuple of ordered keys for an [`OrderedProbe`].
// v2-guard: law-trait
pub trait IndexKey: Sized {
    #[doc(hidden)]
    fn into_probe_values(self) -> Result<Vec<Value>, Error>;
}

impl<T: FieldType + KeyDomain> IndexKey for T {
    fn into_probe_values(self) -> Result<Vec<Value>, Error> {
        Ok(vec![self.to_value()?])
    }
}

macro_rules! tuple_index_key {
    ($($idx:tt $ty:ident),+) => {
        impl<$($ty: FieldType + KeyDomain),+> IndexKey for ($($ty,)+) {
            fn into_probe_values(self) -> Result<Vec<Value>, Error> {
                Ok(vec![$(self.$idx.to_value()?),+])
            }
        }
    };
}

tuple_index_key!(0 A);
tuple_index_key!(0 A, 1 B);
tuple_index_key!(0 A, 1 B, 2 C);
tuple_index_key!(0 A, 1 B, 2 C, 3 D);
tuple_index_key!(0 A, 1 B, 2 C, 3 D, 4 E);
tuple_index_key!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F);

/// A strongly typed probe of an ordered index with key type `K`.
#[derive(Clone, Debug)]
pub enum OrderedProbe<K> {
    /// All visible rows at this exact key.
    Exact(K),
    /// All visible ties at the greatest key below `key` (or equal if `inclusive`).
    Predecessor {
        key: K,
        inclusive: bool,
        lower: Option<K>,
    },
    /// All visible ties at the least key above `key` (or equal if `inclusive`).
    Successor {
        key: K,
        inclusive: bool,
        upper: Option<K>,
    },
}

impl<K> OrderedProbe<K> {
    /// Exact match on key `key`.
    pub fn exact(key: K) -> Self {
        Self::Exact(key)
    }

    /// Strict predecessor below `key`.
    pub fn pred(key: K) -> Self {
        Self::Predecessor {
            key,
            inclusive: false,
            lower: None,
        }
    }

    /// Strict successor above `key`.
    pub fn succ(key: K) -> Self {
        Self::Successor {
            key,
            inclusive: false,
            upper: None,
        }
    }

    /// Include ties at `key` itself in a predecessor or successor probe.
    #[must_use]
    pub fn inclusive(self) -> Self {
        match self {
            Self::Exact(key) => Self::Exact(key),
            Self::Predecessor { key, lower, .. } => Self::Predecessor {
                key,
                inclusive: true,
                lower,
            },
            Self::Successor { key, upper, .. } => Self::Successor {
                key,
                inclusive: true,
                upper,
            },
        }
    }

    /// Confine a predecessor probe to keys at or above `bound`.
    #[must_use]
    pub fn bounded_below(self, bound: K) -> Self {
        match self {
            Self::Predecessor { key, inclusive, .. } => Self::Predecessor {
                key,
                inclusive,
                lower: Some(bound),
            },
            other @ (Self::Exact(_) | Self::Successor { .. }) => other,
        }
    }

    /// Confine a successor probe to keys at or below `bound`.
    #[must_use]
    pub fn bounded_above(self, bound: K) -> Self {
        match self {
            Self::Successor { key, inclusive, .. } => Self::Successor {
                key,
                inclusive,
                upper: Some(bound),
            },
            other @ (Self::Exact(_) | Self::Predecessor { .. }) => other,
        }
    }
}

/// A strongly typed probe of a set (`each`) or computed postings index.
#[derive(Clone, Debug)]
pub enum SetProbe<T> {
    /// Rows posted under this key.
    Exact(T),
    /// Rows posted under every listed key.
    All(Vec<T>),
    /// Rows posted under any listed key.
    Any(Vec<T>),
    /// Rows posted under a key in `low..=high`.
    Range(T, T),
}

impl<T> SetProbe<T> {
    pub fn exact(key: T) -> Self {
        Self::Exact(key)
    }

    pub fn all(keys: impl IntoIterator<Item = T>) -> Self {
        Self::All(keys.into_iter().collect())
    }

    pub fn any(keys: impl IntoIterator<Item = T>) -> Self {
        Self::Any(keys.into_iter().collect())
    }

    pub fn range(low: T, high: T) -> Self {
        Self::Range(low, high)
    }
}

impl<T> From<T> for SetProbe<T> {
    fn from(value: T) -> Self {
        Self::Exact(value)
    }
}

#[doc(hidden)]
pub fn lower_ordered_probe<K: IndexKey>(probe: OrderedProbe<K>) -> Result<RawIndexProbe, Error> {
    match probe {
        OrderedProbe::Exact(key) => {
            let values = key.into_probe_values()?;
            Ok(RawIndexProbe::Predecessor {
                lower: Some(values.clone()),
                key: values,
                inclusive: true,
            })
        }
        OrderedProbe::Predecessor {
            key,
            inclusive,
            lower,
        } => Ok(RawIndexProbe::Predecessor {
            key: key.into_probe_values()?,
            inclusive,
            lower: lower.map(IndexKey::into_probe_values).transpose()?,
        }),
        OrderedProbe::Successor {
            key,
            inclusive,
            upper,
        } => Ok(RawIndexProbe::Successor {
            key: key.into_probe_values()?,
            inclusive,
            upper: upper.map(IndexKey::into_probe_values).transpose()?,
        }),
    }
}

#[doc(hidden)]
pub fn lower_interval_probe<T: FieldType + KeyDomain>(point: T) -> Result<RawIndexProbe, Error> {
    Ok(RawIndexProbe::Stab(point.to_value()?))
}

#[doc(hidden)]
pub fn lower_spatial_probe<const D: usize>(area: SpatialBox<D>) -> Result<RawIndexProbe, Error> {
    RawIndexProbe::overlapping(area)
}

#[doc(hidden)]
pub fn lower_partitioned_spatial_probe<P: FieldType + Eq + KeyDomain, const D: usize>(
    (partition, area): (P, SpatialBox<D>),
) -> Result<RawIndexProbe, Error> {
    RawIndexProbe::overlapping_in(partition, area)
}

#[doc(hidden)]
pub fn lower_set_probe<T: FieldType + OrderedKey>(
    probe: SetProbe<T>,
) -> Result<RawIndexProbe, Error> {
    match probe {
        SetProbe::Exact(key) => Ok(RawIndexProbe::Exact(key.to_value()?)),
        SetProbe::All(keys) => Ok(RawIndexProbe::All(
            keys.into_iter()
                .map(FieldType::to_value)
                .collect::<Result<_, _>>()?,
        )),
        SetProbe::Any(keys) => Ok(RawIndexProbe::Any(
            keys.into_iter()
                .map(FieldType::to_value)
                .collect::<Result<_, _>>()?,
        )),
        SetProbe::Range(low, high) => Ok(RawIndexProbe::Range(low.to_value()?, high.to_value()?)),
    }
}
