//! The head holds two cold links and a scheduling declaration digest.
//! The forward tree owns each canonical image. The reverse tree lets the
//! first edit after reopen find bridges without reconstructing every lane.
use super::{Arc, Bounds, Cover, Envelope, Error, FootprintIndex, Layer, RankedFootprint};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec};
use worth_value::FootprintCover as CoverWire;
pub(crate) use worth_value::FootprintWire;

impl FootprintIndex {
    pub(crate) fn wire(
        &self,
        binding: Option<[u8; 32]>,
        out: &mut Outgoing<'_>,
    ) -> Result<Option<FootprintWire>, Error> {
        let Some(binding) = binding.filter(|_| !self.rebuild) else {
            return Ok(None);
        };
        let mut layers = Vec::new();
        for (&stage, layer) in &self.layers {
            if !layer.by_id.is_empty() {
                layers.push((
                    stage,
                    (put_tree(&layer.by_id, out)?, put_tree(&layer.reverse, out)?),
                ));
            }
        }
        Ok(Some(FootprintWire { binding, layers }))
    }

    pub(crate) fn take(
        wire: Option<FootprintWire>,
        binding: Option<[u8; 32]>,
        incoming: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        let mut index = Self::new(incoming.pages());
        index.rebuild = binding.is_some();
        if let Some(image) = wire {
            let compatible = Some(image.binding) == binding;
            for (stage, (images, lanes)) in image.layers {
                // Consume links even when a declaration has changed.
                let by_id = take_tree(images, incoming)?;
                let reverse = take_tree(lanes, incoming)?;
                if compatible {
                    index.layers.insert(stage, Layer { by_id, reverse });
                }
            }
            if compatible {
                index.rebuild = false;
            }
        }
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
