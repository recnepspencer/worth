use worth_query_decl::lowering::RankedFootprint;
use worth_query_decl::lowering::{
    Declares, Entity, FieldRef, FieldType, Producer, SettledProducer, WorthEntity, WorthProducer,
};

registrations! {
    /// Project the footprint for W's stage. The source selected by
    /// `#[worth(footprint = Source)]` must settle on the same root first.
    /// For a child ranked through a parent reference, the source produces
    /// one value per parent. Omitting this registration refuses open.
    /// Increment the version whenever the projection changes.
    ///
    /// ```
    /// # use worth_query_decl::*;
    /// # use worth_query_host::Footprint;
    /// # #[derive(WorthEntity)] #[worth(name = "plan.track")] pub struct Track { pub code: i64 }
    /// # #[derive(WorthEntity)] #[worth(name = "plan.job", disclosed_with = Track)]
    /// # pub struct Job { pub track: EntityRef<Track>, pub position: u64 }
    /// #[derive(WorthProducer)]
    /// #[worth(name = "plan.extent", subject = Job, output = u64, rank = Job::POSITION, owner = Job::TRACK)]
    /// pub struct Extent;
    /// #[derive(WorthProducer)]
    /// #[worth(name = "plan.place", subject = Job, output = u64, rank = Job::POSITION, owner = Job::TRACK, footprint = Extent)]
    /// pub struct Place;
    /// worth_program! {
    ///     pub struct Plan; name: "plan.program",
    ///     declare: [Track, Job, Extent, Place],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn project(builder: worth_query_host::HomeBuilder<Plan>) {
    ///     let _ = builder.footprint(Job::POSITION, |at| Footprint::Keys(vec![at])).stage_footprint::<Place>(1, |at| Footprint::Keys(vec![at]).into());
    /// }
    /// ```
    ///
    /// Only a stage the program declares projects:
    ///
    /// ```compile_fail
    /// # use worth_query_decl::*;
    /// # use worth_query_host::Footprint;
    /// # #[derive(WorthEntity)] #[worth(name = "plan.track")] pub struct Track { pub code: i64 }
    /// # #[derive(WorthEntity)] #[worth(name = "plan.job", disclosed_with = Track)]
    /// # pub struct Job { pub track: EntityRef<Track>, pub position: u64 }
    /// #[derive(WorthProducer)]
    /// #[worth(name = "plan.extent", subject = Job, output = u64, rank = Job::POSITION, owner = Job::TRACK)]
    /// pub struct Extent;
    /// #[derive(WorthProducer)]
    /// #[worth(name = "plan.place", subject = Job, output = u64, rank = Job::POSITION, owner = Job::TRACK, footprint = Extent)]
    /// pub struct Place;
    /// worth_program! {
    ///     pub struct Plan; name: "plan.program",
    ///     declare: [Track, Job, Extent],
    ///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    /// }
    /// fn project(builder: worth_query_host::HomeBuilder<Plan>) {
    ///     let _ = builder.footprint(Job::POSITION, |at| Footprint::Keys(vec![at])).stage_footprint::<Place>(1, |at| Footprint::Keys(vec![at]).into());
    /// }
    /// ```
    #[must_use]
    pub fn stage_footprint<W>(
        mut self,
        version: u64,
        extract: impl Fn(<W::Footprint as WorthProducer>::Output) -> RankedFootprint
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: SettledProducer<Footprint: WorthProducer>,
        P: Declares<Producer, W> + Declares<Producer, W::Footprint>,
    {
        self.bindings().settlement.stage_footprint::<W>(version, extract);
        self
    }

    /// Compute a conservative footprint once per dirty ranked root from
    /// one open authored field. With stage projections, the authored
    /// edges order complete prerequisite chains across ranks. Other
    /// stages and children inherit this extent by default. A ranked producer
    /// without this binding needs a registered stage projection or an explicit
    /// `footprint = global("reason")` declaration, or open returns `Error::Schema`.
    /// Use [`worth_query_decl::lowering::Footprint::SpatialBoxes3D`] for disjoint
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
        self.bindings().settlement.footprint(field, version, extract);
        self
    }
}
