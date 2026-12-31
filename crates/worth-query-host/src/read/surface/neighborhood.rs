//! Keep each relation's endpoint types and traversal direction together.
macro_rules! neighborhood {
    ($single:ident, $from:ident, $to:ident, $direction:ident) => {
        fn $single<R: WorthRelation>(
            &self,
            source: EntityRef<R::$from>,
            rows: usize,
        ) -> Result<Walk<R::$to>, Error>
        where
            P: Declares<Relation, R>,
        {
            match self.door() {
                source::Door::Pin(pin) => {
                    pin.adjacent::<R, R::$to>((source.id(), EdgeDirection::$direction), rows)
                }
                source::Door::Confined(c) => {
                    c.adjacent::<R, R::$to>(source.id(), EdgeDirection::$direction, rows)
                }
            }
        }
    };
}
pub(super) use neighborhood;
