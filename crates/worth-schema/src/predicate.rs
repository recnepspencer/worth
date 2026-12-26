//! Physical index predicates shared by disclosure and tracked invalidation.
use std::collections::BTreeSet;
use worth_value::Value;

/// A physical predicate over one installed index aspect.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexQuery {
    Exact(Value),
    All(Vec<Value>),
    Any(Vec<Value>),
    Range(Value, Value),
    /// The endpoint is inclusive. A successful seek contracts it to the first visible key.
    Neighbor {
        key: Vec<u8>,
        end: Option<Vec<u8>>,
        predecessor: bool,
        inclusive: bool,
    },
    Stab(Value),
    Spatial(worth_ptree::Aabb),
    /// Cover, exact corners and tagged equality key (empty for an unpartitioned grid).
    Overlap(worth_ptree::Aabb, ([f64; 3], [f64; 3]), Vec<u8>),
}

type Bounds = ([f64; 3], [f64; 3]);

impl IndexQuery {
    /// Exact overlap requires the same tagged partition and closed box contact.
    pub fn overlaps((key, a): (&[u8], &Bounds), (other, b): (&[u8], &Bounds)) -> bool {
        key == other && worth_id::closed_extents_meet((&a.0, &a.1), (&b.0, &b.1))
    }

    /// A stab is a closed point interval in the ordered key space.
    pub fn stabs(point: &Value, low: &[u8], high: &[u8]) -> bool {
        point.ordered_key().is_some_and(|key| {
            let point = [key.as_slice()];
            worth_id::closed_extents_meet((&[low], &[high]), (&point, &point))
        })
    }

    /// Ordered keys include their type tag, so empty denotes no equality prefix.
    pub fn spatial_key(&self) -> &[u8] {
        if let Self::Overlap(_, _, key) = self {
            key
        } else {
            &[]
        }
    }

    /// Select the physical slot, including when an aspect also has an ordered index.
    pub fn uses(&self, index: &crate::IndexDecl) -> bool {
        use crate::IndexDecl as I;
        match self {
            Self::Exact(_) | Self::All(_) | Self::Any(_) | Self::Range(..) => {
                matches!(index, I::Multikey { .. })
            }
            Self::Neighbor { .. } => matches!(index, I::Ordered { .. }),
            Self::Stab(_) => matches!(index, I::Interval { .. }),
            Self::Spatial(_) | Self::Overlap(..) => matches!(index, I::Spatial { .. }),
        }
    }

    pub fn keys(&self) -> Option<KeyProbe<'_>> {
        match self {
            Self::Exact(k) => Some(KeyProbe::Exact(k)),
            Self::All(keys) => Some(KeyProbe::All(keys)),
            Self::Any(keys) => Some(KeyProbe::Any(keys)),
            Self::Range(low, high) => Some(KeyProbe::Range(low, high)),
            Self::Neighbor { .. } | Self::Stab(_) | Self::Spatial(_) | Self::Overlap(..) => None,
        }
    }
}

/// One multikey probe.
#[derive(Clone, Copy, Debug)]
pub enum KeyProbe<'a> {
    Exact(&'a Value),
    All(&'a [Value]),
    Any(&'a [Value]),
    Range(&'a Value, &'a Value),
}

impl KeyProbe<'_> {
    /// Compile key bytes once for all rows of a disclosed scan.
    pub fn matcher(self) -> impl Fn(&BTreeSet<Vec<u8>>) -> bool {
        let wanted = Wanted::of(self);
        move |keys| wanted.matches(keys)
    }
}

/// A multikey probe in key bytes.
enum Wanted {
    All(Vec<Vec<u8>>),
    Any(Vec<Vec<u8>>),
    Range(Vec<u8>, Vec<u8>),
    Nothing,
}

impl Wanted {
    fn of(probe: KeyProbe<'_>) -> Self {
        let bytes = |keys: &[Value]| {
            keys.iter()
                .map(Value::ordered_key)
                .collect::<Option<Vec<_>>>()
        };
        match probe {
            KeyProbe::Exact(key) => {
                Value::ordered_key(key).map_or(Self::Nothing, |key| Self::All(vec![key]))
            }
            KeyProbe::All(keys) if !keys.is_empty() => bytes(keys).map_or(Self::Nothing, Self::All),
            KeyProbe::All(_) => Self::Nothing,
            KeyProbe::Any(keys) => Self::Any(keys.iter().filter_map(Value::ordered_key).collect()),
            KeyProbe::Range(low, high) => match (Value::ordered_key(low), Value::ordered_key(high))
            {
                (Some(low), Some(high)) if low <= high => Self::Range(low, high),
                _ => Self::Nothing,
            },
        }
    }

    fn matches(&self, keys: &BTreeSet<Vec<u8>>) -> bool {
        match self {
            Self::All(wanted) => wanted.iter().all(|key| keys.contains(key)),
            Self::Any(wanted) => wanted.iter().any(|key| keys.contains(key)),
            Self::Range(low, high) => keys.range(low.clone()..=high.clone()).next().is_some(),
            Self::Nothing => false,
        }
    }
}
