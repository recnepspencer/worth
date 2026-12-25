use super::{corners, Cover, Envelope, Error, Partition};

impl crate::pages::PageCodec for Cover {
    type Wire = (
        ((Partition, Partition), u64),
        ((Vec<u8>, Option<Vec<u8>>), Option<([u64; 3], [u64; 3])>),
    );
    fn wire(&self, _: &mut crate::pages::Outgoing<'_>) -> Result<Self::Wire, Error> {
        let c = self.0.as_ref().ok_or(Error::Corrupt("empty watch cover"))?;
        Ok((
            ((c.first.clone(), c.last.clone()), c.limit),
            (
                (c.low.clone(), c.high.clone()),
                c.area
                    .map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits))),
            ),
        ))
    }
    fn unwire(
        (((first, last), limit), ((low, high), area)): Self::Wire,
        _: &mut crate::pages::Incoming<'_>,
    ) -> Result<Self, Error> {
        if first > last {
            return Err(Error::Corrupt("invalid watch partitions"));
        }
        Ok(Self(Some(Envelope {
            first,
            last,
            limit,
            low,
            high,
            area: area.map(corners),
        })))
    }
}
