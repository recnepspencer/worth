use super::*;

impl<P> PreviewSnapshot<'_, P> {
    /// Canonical pairs with both ends in the same disclosed spatial
    /// selection. Use `IndexProbe::overlapping_in` for a partitioned index.
    #[inline]
    pub fn settled_pairs_in<W: WorthPairProducer>(
        &self,
        probe: &IndexProbe,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.settled.settled_pairs_in::<W>(probe, clearance)
    }

    #[inline]
    pub fn pairs_of<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.settled.pairs_of::<W>(end)
    }

    #[inline]
    pub fn pairs_of_right<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Right>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.settled.pairs_of_right::<W>(end)
    }

    #[inline]
    pub fn pairs_of_within<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.settled.pairs_of_within::<W>(end, clearance)
    }
}
