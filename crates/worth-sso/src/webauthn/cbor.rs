//! The canonical CBOR (RFC 8949 §4.2, as CTAP2 requires) that WebAuthn
//! attestation objects and COSE keys arrive in. Every length is definite
//! and shortest, map keys ascend strictly, and tags and floats are
//! refused, so one byte string has one reading.

/// The deepest nesting read.
const DEPTH: usize = 8;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Cbor<'a> {
    Uint(u64),
    /// `-1 - n`.
    Negative(u64),
    Bytes(&'a [u8]),
    Text(&'a str),
    Array(Vec<Cbor<'a>>),
    Map(Vec<(Cbor<'a>, Cbor<'a>)>),
    Bool(bool),
    Null,
}

impl<'a> Cbor<'a> {
    /// The one item `bytes` holds, with nothing after it.
    pub(crate) fn decode(bytes: &'a [u8]) -> Option<Self> {
        let (item, used) = Self::decode_prefix(bytes)?;
        (used == bytes.len()).then_some(item)
    }

    /// The item `bytes` starts with, and how many bytes it took.
    pub(crate) fn decode_prefix(bytes: &'a [u8]) -> Option<(Self, usize)> {
        let mut reader = Reader { bytes, at: 0 };
        let item = reader.item(0)?;
        Some((item, reader.at))
    }

    /// A map's value under integer key `key`.
    pub(crate) fn int_key(&self, key: i64) -> Option<&Cbor<'a>> {
        self.member(|k| k.as_int() == Some(key))
    }

    /// A map's value under text key `key`.
    pub(crate) fn text_key(&self, key: &str) -> Option<&Cbor<'a>> {
        self.member(|k| *k == Cbor::Text(key))
    }

    fn member(&self, matches: impl Fn(&Cbor<'a>) -> bool) -> Option<&Cbor<'a>> {
        let Self::Map(members) = self else {
            return None;
        };
        members.iter().find(|(k, _)| matches(k)).map(|(_, v)| v)
    }

    pub(crate) fn as_int(&self) -> Option<i64> {
        if let Self::Uint(n) = *self {
            i64::try_from(n).ok()
        } else if let Self::Negative(n) = *self {
            i64::try_from(n).ok().map(|n| -1 - n)
        } else {
            None
        }
    }

    pub(crate) fn as_bytes(&self) -> Option<&'a [u8]> {
        if let Self::Bytes(bytes) = *self {
            Some(bytes)
        } else {
            None
        }
    }

    pub(crate) fn as_text(&self) -> Option<&'a str> {
        if let Self::Text(text) = *self {
            Some(text)
        } else {
            None
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let taken = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    /// The head's major type and argument, refusing a longer encoding
    /// than the argument needs and every indefinite length.
    fn head(&mut self) -> Option<(u8, u64)> {
        let initial = *self.take(1)?.first()?;
        let (major, info) = (initial >> 5, initial & 0x1f);
        let (width, least) = match info {
            0..=23 => return Some((major, u64::from(info))),
            24 => (1, 24),
            25 => (2, 0x100),
            26 => (4, 0x1_0000),
            27 => (8, 0x1_0000_0000),
            _ => return None,
        };
        let argument = self
            .take(width)?
            .iter()
            .fold(0u64, |n, byte| (n << 8) | u64::from(*byte));
        (argument >= least).then_some((major, argument))
    }

    /// A count of items, each at least one byte, so a count past what
    /// remains is refused before anything is allocated.
    fn count(&self, n: u64) -> Option<usize> {
        let n = usize::try_from(n).ok()?;
        (n <= self.bytes.len().saturating_sub(self.at)).then_some(n)
    }

    fn item(&mut self, depth: usize) -> Option<Cbor<'a>> {
        let (major, argument) = self.head()?;
        let length = usize::try_from(argument).ok();
        match major {
            0 => Some(Cbor::Uint(argument)),
            1 => Some(Cbor::Negative(argument)),
            2 => self.take(length?).map(Cbor::Bytes),
            3 => std::str::from_utf8(self.take(length?)?)
                .ok()
                .map(Cbor::Text),
            4 if depth < DEPTH => {
                let n = self.count(argument)?;
                let items = (0..n).map(|_| self.item(depth + 1));
                items.collect::<Option<_>>().map(Cbor::Array)
            }
            5 if depth < DEPTH => self.map(argument, depth + 1),
            7 => match argument {
                20 => Some(Cbor::Bool(false)),
                21 => Some(Cbor::Bool(true)),
                22 => Some(Cbor::Null),
                _ => None,
            },
            _ => None,
        }
    }

    /// Map keys must ascend by length, then bytewise, so none repeats.
    fn map(&mut self, n: u64, depth: usize) -> Option<Cbor<'a>> {
        let n = self.count(n)?;
        let mut members = Vec::with_capacity(n);
        let mut last: Option<&[u8]> = None;
        for _ in 0..n {
            let start = self.at;
            let key = self.item(depth)?;
            let encoded = self.bytes.get(start..self.at)?;
            if last.is_some_and(|last| (last.len(), last) >= (encoded.len(), encoded)) {
                return None;
            }
            last = Some(encoded);
            members.push((key, self.item(depth)?));
        }
        Some(Cbor::Map(members))
    }
}
