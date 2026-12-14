use super::HomeBuilder;
use worth_query_decl::{Declares, FieldRef, FieldType, RankedFootprint, WorthEntity, WorthProgram};

impl<P: WorthProgram> HomeBuilder<P> {
    /// Compute a conservative footprint once per dirty ranked root from
    /// one open authored field. It covers every stage and emitted child.
    #[must_use]
    pub fn footprint<
        E: WorthEntity,
        T: FieldType + 'static,
        const I: u16,
        F: Into<RankedFootprint>,
    >(
        mut self,
        field: FieldRef<E, T, I>,
        extract: impl Fn(T) -> F + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<E>,
    {
        self.producers.footprint(field, extract);
        self
    }
}
