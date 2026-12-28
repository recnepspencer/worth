//! A producer builds a map once. Graph forks and prior images then share
//! one sorted array, including the field arrays of individual rows.
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Frozen<K, V>(Option<Arc<Vec<(K, V)>>>);

impl<K, V> Default for Frozen<K, V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K, V> From<BTreeMap<K, V>> for Frozen<K, V> {
    fn from(map: BTreeMap<K, V>) -> Self {
        Self((!map.is_empty()).then(|| Arc::new(map.into_iter().collect())))
    }
}

impl<K: Ord, V> Frozen<K, V> {
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, (K, V)> {
        self.0.as_deref().map_or(&[][..], Vec::as_slice).iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V>
    where
        K: Clone,
        V: Clone,
    {
        self.0
            .iter_mut()
            .flat_map(|entries| Arc::make_mut(entries).iter_mut().map(|(_, v)| v))
    }

    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        let entries = self.0.as_ref()?;
        let at = entries.binary_search_by(|(k, _)| k.cmp(key)).ok()?;
        entries.get(at).map(|(_, v)| v)
    }

    pub(crate) fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    pub(crate) fn partition(&self, later: impl Fn(&K) -> bool) -> (Self, Self)
    where
        K: Clone,
        V: Clone,
    {
        let (ready, delayed): (Vec<_>, Vec<_>) = self.iter().cloned().partition(|(k, _)| !later(k));
        let freeze = |v: Vec<_>| Self((!v.is_empty()).then(|| Arc::new(v)));
        (freeze(ready), freeze(delayed))
    }
}

impl<K: Ord + WorthBinaryValue, V: WorthBinaryValue> WorthBinaryValue for Frozen<K, V> {
    const FINGERPRINT: TypeFingerprint = BTreeMap::<K, V>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = BTreeMap::<K, V>::MIN_WIRE_BYTES;
    const REFERENCES: worth_value::References = BTreeMap::<K, V>::REFERENCES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        self.0.as_deref().unwrap_or(&Vec::new()).encode(out)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let entries = Vec::<(K, V)>::decode(input)?;
        if !entries.is_sorted_by(|(a, _), (b, _)| a < b) {
            return Err(Error::NonCanonical {
                reason: "map keys are not strictly ascending",
            });
        }
        Ok(Self((!entries.is_empty()).then(|| Arc::new(entries))))
    }
}
