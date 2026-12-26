use super::HomeBuilder;
use worth_query_decl::{
    Declares, Entity, FieldRef, FieldType, Producer, RankedFootprint, StageFootprint, WorthEntity,
    WorthProducer, WorthProgram,
};

impl<P: WorthProgram> HomeBuilder<P> {
    /// Project the footprint for W's stage. The source selected by
    /// `#[worth(footprint = Source)]` must settle on the same root first.
    /// Increment the version whenever the projection changes.
    ///
    /// ```
    /// # use worth_query_decl::*;
    /// # #[derive(WorthSchema)] #[worth(entity = "plan.track")] pub struct Track { pub code: i64 }
    /// # #[derive(WorthSchema)] #[worth(entity = "plan.job", disclosed_with = Track)]
    /// # pub struct Job { pub track: EntityRef<Track>, pub position: u64 }
    /// #[derive(WorthProducer)]
    /// #[worth(producer = "plan.extent", evaluation = fresh, output = u64, reads(Job), required,
    ///     rank = Job::POSITION, owner = Job::TRACK, stage = 0)]
    /// pub struct Extent;
    /// #[derive(WorthProducer)]
    /// #[worth(producer = "plan.place", evaluation = fresh, output = u64, reads(Job), required,
    ///     rank = Job::POSITION, owner = Job::TRACK, footprint = Extent)]
    /// pub struct Place;
    /// worth_program! {
    ///     pub struct Plan; name: "plan.program", entities: [Track, Job],
    ///     producers: [Extent, Place],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn project(builder: worth_query_host::HomeBuilder<Plan>) {
    ///     let _ = builder.stage_footprint::<Place>(1, |at| Footprint::Keys(vec![at]).into());
    /// }
    /// ```
    ///
    /// Only a stage the program declares projects:
    ///
    /// ```compile_fail
    /// # use worth_query_decl::*;
    /// # #[derive(WorthSchema)] #[worth(entity = "plan.track")] pub struct Track { pub code: i64 }
    /// # #[derive(WorthSchema)] #[worth(entity = "plan.job", disclosed_with = Track)]
    /// # pub struct Job { pub track: EntityRef<Track>, pub position: u64 }
    /// #[derive(WorthProducer)]
    /// #[worth(producer = "plan.extent", evaluation = fresh, output = u64, reads(Job), required,
    ///     rank = Job::POSITION, owner = Job::TRACK, stage = 0)]
    /// pub struct Extent;
    /// #[derive(WorthProducer)]
    /// #[worth(producer = "plan.place", evaluation = fresh, output = u64, reads(Job), required,
    ///     rank = Job::POSITION, owner = Job::TRACK, footprint = Extent)]
    /// pub struct Place;
    /// worth_program! {
    ///     pub struct Plan; name: "plan.program", entities: [Track, Job],
    ///     producers: [Extent],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn project(builder: worth_query_host::HomeBuilder<Plan>) {
    ///     let _ = builder.stage_footprint::<Place>(1, |at| Footprint::Keys(vec![at]).into());
    /// }
    /// ```
    #[must_use]
    pub fn stage_footprint<W>(
        mut self,
        version: u64,
        extract: impl Fn(<W::Source as WorthProducer>::Output) -> RankedFootprint
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: StageFootprint,
        P: Declares<Producer, W> + Declares<Producer, W::Source>,
    {
        self.producers.stage_footprint::<W>(version, extract);
        self
    }

    /// Compute a conservative footprint once per dirty ranked root from
    /// one open authored field. With stage projections, the authored
    /// edges order complete prerequisite chains across ranks. Other
    /// stages and emitted children inherit this extent by default.
    /// Use [`worth_query_decl::Footprint::SpatialBoxes3D`] for disjoint
    /// zones. Each box participates independently in overlap checks, and
    /// a scope keeps separate partitions apart.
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
        P: Declares<Entity, E>,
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
        P: Declares<Entity, E>,
    {
        self.producers.footprint(field, version, extract);
        self
    }
}
