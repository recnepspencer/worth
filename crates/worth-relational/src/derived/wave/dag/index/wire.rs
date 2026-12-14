//! The head holds two cold links and a scheduling declaration digest.
//! The forward tree owns each canonical image. The reverse tree lets the
//! first edit after reopen find bridges without reconstructing every lane.
use super::{
    Arc, Axis, Bounds, Cover, EntityId, Envelope, Error, FootprintIndex, Lane, RankedFootprint,
};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec, TreeWire};

type LaneWire = (u8, (u64, Option<EntityId>));
type PartitionWire = (u64, LaneWire);
type CoverWire = ((PartitionWire, PartitionWire), ((u64, u64), (Axis, Axis)));
pub(crate) type FootprintWire = ([u8; 32], (TreeWire<u64>, TreeWire<CoverWire>));

impl FootprintIndex {
    pub(crate) fn wire(
        &self,
        binding: Option<[u8; 32]>,
        out: &mut Outgoing<'_>,
    ) -> Result<Option<FootprintWire>, Error> {
        let Some(binding) = binding else {
            return Ok(None);
        };
        if self.rebuild || self.by_id.is_empty() {
            return Ok(None);
        }
        Ok(Some((
            binding,
            (put_tree(&self.by_id, out)?, put_tree(&self.reverse, out)?),
        )))
    }

    pub(crate) fn take(
        wire: Option<FootprintWire>,
        binding: Option<[u8; 32]>,
        incoming: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        if let Some((stored, (images, lanes))) = wire {
            // Consume links even when a declaration has changed.
            let by_id = take_tree(images, incoming)?;
            let reverse = take_tree(lanes, incoming)?;
            if Some(stored) == binding {
                return Ok(Self {
                    by_id,
                    reverse,
                    rebuild: false,
                });
            }
        }
        let mut index = Self::new(incoming.pages());
        index.rebuild = binding.is_some();
        Ok(index)
    }
}

impl PageCodec for Arc<RankedFootprint> {
    type Wire = RankedFootprint;
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((**self).clone())
    }
    fn unwire(image: Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Arc::new(image))
    }
}

impl PageCodec for Lane {
    type Wire = LaneWire;
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok(match *self {
            Self::Population => (0, (0, None)),
            Self::Barrier => (1, (0, None)),
            Self::Key(key) => (2, (key, None)),
            Self::Reader(id) => (3, (0, Some(id))),
            Self::Interval => (4, (0, None)),
            Self::Spatial => (5, (0, None)),
        })
    }
    fn unwire(wire: Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        match wire {
            (0, (0, None)) => Ok(Self::Population),
            (1, (0, None)) => Ok(Self::Barrier),
            (2, (key, None)) => Ok(Self::Key(key)),
            (3, (0, Some(id))) => Ok(Self::Reader(id)),
            (4, (0, None)) => Ok(Self::Interval),
            (5, (0, None)) => Ok(Self::Spatial),
            _ => Err(Error::Corrupt("footprint lane")),
        }
    }
}
impl PageCodec for Bounds {
    type Wire = (Axis, Axis);
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.low, self.high))
    }
    fn unwire((low, high): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        if low.iter().zip(high).any(|(&l, h)| l > h) {
            return Err(Error::Corrupt("footprint bounds"));
        }
        Ok(Self { low, high })
    }
}
impl PageCodec for Cover {
    type Wire = CoverWire;
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        let e = self
            .0
            .as_ref()
            .ok_or(Error::Corrupt("empty footprint cover"))?;
        Ok((
            (e.first.wire(out)?, e.last.wire(out)?),
            ((e.min, e.max), e.area.wire(out)?),
        ))
    }
    fn unwire(
        ((first, last), ((min, max), area)): Self::Wire,
        incoming: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        let first = super::Partition::unwire(first, incoming)?;
        let last = super::Partition::unwire(last, incoming)?;
        if first > last || min > max {
            return Err(Error::Corrupt("footprint cover"));
        }
        Ok(Self(Some(Envelope {
            first,
            last,
            min,
            max,
            area: Bounds::unwire(area, incoming)?,
        })))
    }
}
