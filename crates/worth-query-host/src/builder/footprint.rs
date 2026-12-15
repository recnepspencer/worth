use super::HomeBuilder;
use worth_query_decl::{
    Declares, FieldRef, FieldType, RankedFootprint, StageFootprint, WorthEntity, WorthProducer,
    WorthProgram,
};

impl<P: WorthProgram> HomeBuilder<P> {
    /// Project the footprint for W's stage. The source selected by
    /// `#[worth(footprint = Source)]` must settle on the same root first.
    /// Increment the version whenever the projection changes.
    #[must_use]
    pub fn stage_footprint<W: StageFootprint>(
        mut self,
        version: u64,
        extract: impl Fn(<W::Source as WorthProducer>::Output) -> RankedFootprint
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.producers.stage_footprint::<W>(version, extract);
        self
    }

    /// Compute a conservative footprint once per dirty ranked root from
    /// one open authored field. With stage projections, the authored
    /// edges order complete prerequisite chains across ranks. Other
    /// stages and emitted children inherit this extent by default.
    #[must_use]
    pub fn footprint<
        E: WorthEntity,
        T: FieldType + 'static,
        const I: u16,
        F: Into<RankedFootprint>,
    >(
        self,
        field: FieldRef<E, T, I>,
        extract: impl Fn(T) -> F + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<E>,
    {
        self.footprint_versioned(field, 1, extract)
    }

    /// Bump the version when changing the projection of the same field.
    /// Older heads rebuild their scheduling index on first use.
    #[must_use]
    pub fn footprint_versioned<
        E: WorthEntity,
        T: FieldType + 'static,
        const I: u16,
        F: Into<RankedFootprint>,
    >(
        mut self,
        field: FieldRef<E, T, I>,
        version: u64,
        extract: impl Fn(T) -> F + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<E>,
    {
        self.producers.footprint(field, version, extract);
        self
    }
}
