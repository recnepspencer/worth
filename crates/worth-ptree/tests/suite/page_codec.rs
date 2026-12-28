//! A byte codec for every key, value and summary the suite pages, written
//! only against the public accessors and decode constructors, as a real
//! paged store must be.
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{Aabb, BoxSummary, Count, CountAndMaxStamp, GridKey, IntervalSummary};

pub trait Codec: Sized {
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(input: &mut &[u8]) -> Option<Self>;
}

fn take<const N: usize>(input: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = input.split_first_chunk::<N>()?;
    *input = rest;
    Some(*head)
}

macro_rules! integer {
    ($($ty:ty),*) => {$(
        impl Codec for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend(self.to_le_bytes());
            }
            fn decode(input: &mut &[u8]) -> Option<Self> {
                take(input).map(<$ty>::from_le_bytes)
            }
        }
    )*};
}
integer!(u8, u32, u64, i64);

impl Codec for () {
    fn encode(&self, _: &mut Vec<u8>) {}
    fn decode(_: &mut &[u8]) -> Option<Self> {
        Some(())
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
        self.1.encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        Some((A::decode(input)?, B::decode(input)?))
    }
}

impl<T: Codec> Codec for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(value) => {
                out.push(1);
                value.encode(out);
            }
        }
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        match u8::decode(input)? {
            0 => Some(None),
            1 => T::decode(input).map(Some),
            _ => None,
        }
    }
}

impl Codec for Stamp {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.epoch().get(), self.seq().get()).encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let (epoch, seq) = <(u32, u64)>::decode(input)?;
        Some(Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq)))
    }
}

impl Codec for Count {
    fn encode(&self, out: &mut Vec<u8>) {
        self.get().encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        u64::decode(input).map(Count::new)
    }
}

impl Codec for CountAndMaxStamp {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.count(), self.max_stamp()).encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let (count, newest) = Codec::decode(input)?;
        Some(CountAndMaxStamp::new(count, newest))
    }
}

impl Codec for Aabb {
    fn encode(&self, out: &mut Vec<u8>) {
        for coordinate in self.min().into_iter().chain(self.max()) {
            coordinate.encode(out);
        }
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let mut corner = || -> Option<[i64; 3]> {
            Some([
                i64::decode(input)?,
                i64::decode(input)?,
                i64::decode(input)?,
            ])
        };
        let (min, max) = (corner()?, corner()?);
        Aabb::new(min, max).ok()
    }
}

impl<Id: Codec> Codec for GridKey<Id> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.level().encode(out);
        for word in self.cell() {
            word.encode(out);
        }
        self.id().encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let level = u8::decode(input)?;
        let cell = [
            u64::decode(input)?,
            u64::decode(input)?,
            u64::decode(input)?,
        ];
        Some(GridKey::from_parts(level, cell, Id::decode(input)?))
    }
}

impl Codec for BoxSummary {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.count(), self.bounds()).encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let (count, bounds) = Codec::decode(input)?;
        Some(BoxSummary::new(count, bounds))
    }
}

impl<B: Codec + Clone> Codec for IntervalSummary<B> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.count().encode(out);
        self.lowest().cloned().encode(out);
        self.highest().cloned().encode(out);
    }
    fn decode(input: &mut &[u8]) -> Option<Self> {
        let count = u64::decode(input)?;
        let (lowest, highest) = Codec::decode(input)?;
        Some(IntervalSummary::new(count, lowest, highest))
    }
}
