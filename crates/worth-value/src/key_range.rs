//! Range endpoints in the ordered key grammar used by Value::ordered_key.
use crate::{ColumnReader, ColumnWriter, Error, TypeFingerprint, Value, WorthBinaryValue};
use std::ops::{Bound, RangeBounds};

type Entry<T> = (Vec<u8>, T);

/// A byte interval over ordered keys. Value bounds confine open ends to
/// a single kind. Directional searches use the index's own key domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyRange {
    low: Bound<Vec<u8>>,
    high: Bound<Vec<u8>>,
}

impl KeyRange {
    /// An ordered key is a byte run. Preserve the previous maximum size
    /// of any single endpoint independently of other keys in the column.
    pub const MAX_KEY_BYTES: usize = 1 << 20;

    /// `range` in key form; `None` when an end has no ordered key or the
    /// two ends are of different kinds, so the range holds no value.
    pub fn of(range: &impl RangeBounds<Value>) -> Option<Self> {
        let key = |bound: Bound<&Value>| {
            Some(match bound {
                Bound::Included(value) => Bound::Included(Value::ordered_key(value)?),
                Bound::Excluded(value) => Bound::Excluded(Value::ordered_key(value)?),
                Bound::Unbounded => Bound::Unbounded,
            })
        };
        let (mut low, mut high) = (key(range.start_bound())?, key(range.end_bound())?);
        let kind = |bound: &Bound<Vec<u8>>| match bound {
            Bound::Included(key) | Bound::Excluded(key) => key.first().copied(),
            Bound::Unbounded => None,
        };
        match (kind(&low), kind(&high)) {
            (Some(first), Some(last)) if first != last => return None,
            (Some(kind), None) => {
                high = kind
                    .checked_add(1)
                    .map_or(Bound::Unbounded, |next| Bound::Excluded(vec![next]));
            }
            (None, Some(kind)) => low = Bound::Included(vec![kind]),
            _ => {}
        }
        Some(Self { low, high })
    }

    /// A directional search from a pivot up to an optional inclusive endpoint.
    pub fn gap(key: Vec<u8>, end: Option<Vec<u8>>, predecessor: bool, inclusive: bool) -> Self {
        let pivot = if inclusive {
            Bound::Included(key)
        } else {
            Bound::Excluded(key)
        };
        let far = end.map_or(Bound::Unbounded, Bound::Included);
        if predecessor {
            Self {
                low: far,
                high: pivot,
            }
        } else {
            Self {
                low: pivot,
                high: far,
            }
        }
    }

    /// Whether the value whose ordered key is `key` lies in the range.
    pub fn contains(&self, key: &[u8]) -> bool {
        let low = self.low.as_ref().map(Vec::as_slice);
        let high = self.high.as_ref().map(Vec::as_slice);
        (low, high).contains(key)
    }

    /// The inclusive envelope, ignoring open versus closed endpoints.
    pub fn envelope(&self) -> (Vec<u8>, Option<Vec<u8>>) {
        let endpoint = |b: &Bound<Vec<u8>>| match b {
            Bound::Included(v) | Bound::Excluded(v) => Some(v.clone()),
            Bound::Unbounded => None,
        };
        (
            endpoint(&self.low).unwrap_or_default(),
            endpoint(&self.high),
        )
    }

    /// Set the far endpoint to the nearest hit found inside the search.
    pub fn contract(&mut self, predecessor: bool, hit: Vec<u8>) {
        let end = if predecessor {
            &mut self.low
        } else {
            &mut self.high
        };
        *end = Bound::Included(hit);
    }

    /// Whether the directional search ends at this included key.
    pub fn ends_at(&self, predecessor: bool, key: &[u8]) -> bool {
        let end = if predecessor { &self.low } else { &self.high };
        end.as_ref().map(Vec::as_slice) == Bound::Included(key) && self.contains(key)
    }

    /// Lift both bounds to an index with a secondary discriminator, given
    /// the least and greatest possible values of that discriminator.
    pub fn entries<T: Copy>(&self, (first, last): (T, T)) -> (Bound<Entry<T>>, Bound<Entry<T>>) {
        let low = match &self.low {
            Bound::Included(key) => Bound::Included((key.clone(), first)),
            Bound::Excluded(key) => Bound::Excluded((key.clone(), last)),
            Bound::Unbounded => Bound::Unbounded,
        };
        let high = match &self.high {
            Bound::Included(key) => Bound::Included((key.clone(), last)),
            Bound::Excluded(key) => Bound::Excluded((key.clone(), first)),
            Bound::Unbounded => Bound::Unbounded,
        };
        (low, high)
    }
}

impl WorthBinaryValue for KeyRange {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.key_range", 1);
    const MIN_WIRE_BYTES: usize = 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        for bound in [&self.low, &self.high] {
            out.write(&!matches!(bound, Bound::Unbounded))?;
            if let Bound::Included(key) | Bound::Excluded(key) = bound {
                out.write(&matches!(bound, Bound::Included(_)))?;
                out.write_opaque(key, Self::MAX_KEY_BYTES)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let mut bound = || {
            if !input.read::<bool>()? {
                return Ok::<_, Error>(Bound::Unbounded);
            }
            let included = input.read::<bool>()?;
            let key = input.read_opaque(Self::MAX_KEY_BYTES)?;
            Ok(if included {
                Bound::Included(key)
            } else {
                Bound::Excluded(key)
            })
        };
        Ok(Self {
            low: bound()?,
            high: bound()?,
        })
    }
}
