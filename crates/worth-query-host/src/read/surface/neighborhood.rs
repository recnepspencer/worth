//! Keep each relation's endpoint types and traversal direction together.
macro_rules! neighborhood {
    ($single:ident, $batch:ident, $from:ident, $to:ident, $direction:ident) => {
        fn $single<R: WorthRelation>(
            &self,
            source: EntityRef<R::$from>,
            rows: usize,
        ) -> Result<Walk<R::$to>, Error>
        where
            P: Declares<Relation, R>,
        {
            self.snapshot()
                .inner
                .adjacent::<R, R::$to>((source.id(), EdgeDirection::$direction), rows)
        }

        fn $batch<R, M>(
            &self,
            sources: &[EntityRef<R::$from>],
            rows: usize,
        ) -> Result<NeighborBatch<R::$from, M>, Error>
        where
            R: WorthRelation,
            M: WorthProjection<Of = R::$to>,
            P: Declares<Relation, R>,
        {
            self.snapshot()
                .inner
                .batch::<R, _, M>(sources, EdgeDirection::$direction, rows, |_| Ok(()))
        }
    };
}
pub(super) use neighborhood;

macro_rules! pairs {
    ($method:ident, $side:ident, $limit:expr $(, $clearance:ident)?) => {
        /// Read pairs incident on the selected endpoint, including any coverage gaps.
        fn $method<W: WorthPairProducer>(
            &self,
            end: EndRef<W::$side>,
            $($clearance: f64,)?
        ) -> Result<SettledPage<W::Row>, Error>
        where
            P: Declares<PairProducer, W>,
        {
            let asked = PairsOf::new::<W>(Side::$side, end.to_value()?, $limit)?;
            self.snapshot()
                .inner
                .paired::<W>(&asked, &mut PageRoutes::default())
        }
    };
}
pub(super) use pairs;
