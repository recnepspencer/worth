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
