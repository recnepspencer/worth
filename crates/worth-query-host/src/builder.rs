//! Opening a home with the implementations its program's declarations
//! need: every tier-one producer the program requires, and what each
//! declared action does when a schedule fires it. A home missing a
//! required producer refuses to open, as does one missing the closure of
//! a rule its program declares host-bound.

// Both fluent surfaces register into the very same registries. Only the
// owning builder can change the source, policy or lifecycle of a home.
macro_rules! registrations {
    ($($method:item)*) => {
        impl<P: worth_query_decl::WorthProgram> $crate::builder::HomeBuilder<P> {
            $($method)*
        }
        impl<P: worth_query_decl::WorthPart> $crate::builder::PartBuilder<'_, P> {
            $($method)*
        }
    };
}

mod footprint;
mod recovery;
mod rules;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::Arc;

use worth_authz::{GrantTarget, Rights};
use worth_home::Occurrence;
use worth_home::{LaterAuthority, OpenReport};
use worth_query_decl::{
    Action, ApprovalCase, Approves, Declares, DetailOf, DetailRefusalOf, EndRef, Entity, NoDetail,
    OpenOf, PairProducer, Producer, ProgramDecl, Settled, WorthAction, WorthPairProducer,
    WorthProgram, WorthSettledRow, WorthSubject,
};
use worth_relational::{InitialOwner, ProducerDefect};
use worth_store::{DirectoryMode, Media, StoreSource};

use crate::config::HomeConfig;
use crate::home::{backup, Home, ScheduleRegistry};
use crate::produce::{ProducerReads, ProducerRegistry, ProducerStop, Unproduced};
use crate::rules::RuleRegistry;
use crate::write::Draft;
use crate::{Error, HomeId};

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `media`, recovering it if it was open before. The
    /// program is assembled and checked, and every read and write is
    /// authorized by its declared authorization with every
    /// conflict-of-interest rule its relations declare
    /// ([`ProgramDecl::governed`](worth_query_decl::ProgramDecl::governed));
    /// there is no ungoverned door. A program declaring required producers
    /// opens through [`Home::builder`], which is given their
    /// implementations.
    #[inline]
    pub fn open(
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error> {
        Self::builder(media, config).open()
    }

    /// Inspect the durable snapshot of an existing directory. Programs
    /// with required producers use [`HomeBuilder::open_read_only`].
    #[inline]
    pub fn open_read_only(
        path: impl Into<PathBuf>,
        config: HomeConfig,
    ) -> Result<crate::IsolatedHome<P>, Error> {
        Self::directory(path, DirectoryMode::ExistingOnly, config).open_read_only()
    }

    /// A home on `media`, opened once it is given the implementations its
    /// program declares.
    #[inline]
    pub fn builder(media: impl Media + 'static, config: HomeConfig) -> HomeBuilder<P> {
        HomeBuilder::new(StoreSource::Shared(Arc::new(media)), config)
    }

    /// A directory builder for separate New and Open commands. Nothing
    /// touches the path until [`HomeBuilder::open`] admits the program.
    /// [`HomeBuilder::initial_owner`] can enroll a creator atomically.
    /// [`DirectoryMode::ExistingOnly`] never initializes missing or empty media.
    ///
    /// ```no_run
    /// use worth_query_decl::WorthProgram;
    /// use worth_query_host::{DirectoryMode::ExistingOnly, Home, HomeConfig};
    /// fn reopen<P: WorthProgram>(path: &std::path::Path, config: HomeConfig) {
    ///     let _opened = Home::<P>::directory(path, ExistingOnly, config).open();
    /// }
    /// ```
    #[inline]
    pub fn directory(
        path: impl Into<PathBuf>,
        mode: DirectoryMode,
        config: HomeConfig,
    ) -> HomeBuilder<P> {
        HomeBuilder::new(StoreSource::Directory(path.into(), mode), config)
    }
}

#[derive(Default)]
struct Bindings {
    producers: ProducerRegistry,
    rules: RuleRegistry,
    schedules: ScheduleRegistry,
    installed: crate::home::Installed,
}

/// Registrations lent to a domain crate by [`HomeBuilder::part`]. The part
/// sees only declarations in its own scope, including its explicit uses.
pub struct PartBuilder<'a, M> {
    bindings: &'a mut Bindings,
    part: PhantomData<fn(M) -> M>,
}

impl<M> PartBuilder<'_, M> {
    fn bindings(&mut self) -> &mut Bindings {
        self.bindings
    }
}

/// A home of program `P` not opened yet, gathering the implementations
/// its program declares.
pub struct HomeBuilder<P> {
    source: StoreSource,
    config: HomeConfig,
    bindings: Bindings,
    owner: Result<Option<InitialOwner>, Error>,
    recovery: Option<(HomeId, [u8; 32])>,
    later: LaterAuthority,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> HomeBuilder<P> {
    pub fn installed_release(
        &self,
        deployment: [u8; 32],
    ) -> Result<crate::InstalledRelease<P>, Error> {
        crate::InstalledRelease::new(&self.config, self.bound(), deployment)
    }

    fn new(source: StoreSource, config: HomeConfig) -> Self {
        Self {
            source,
            config,
            bindings: Bindings::default(),
            owner: Ok(None),
            recovery: None,
            later: LaterAuthority::default(),
            program: PhantomData,
        }
        .register_derived()
    }

    /// Enrolls one active principal with exactly these root allows in the
    /// first durable incarnation. Only [`DirectoryMode::CreateOnly`] accepts
    /// this option. [`Self::open`] refuses repeated calls, an empty key or
    /// grant list, duplicate targets or empty rights before touching the path.
    #[must_use]
    pub fn initial_owner(
        mut self,
        key: &[u8],
        grants: impl IntoIterator<Item = (GrantTarget, Rights)>,
    ) -> Self {
        self.owner = match self.owner {
            Ok(None) => Ok(Some(InitialOwner {
                key: key.to_vec(),
                grants: grants.into_iter().collect(),
            })),
            Ok(Some(_)) | Err(_) => Err(Error::unsupported(
                "initial_owner",
                "only one initial owner is allowed",
            )),
        };
        self
    }

    fn bindings(&mut self) -> &mut Bindings {
        &mut self.bindings
    }

    /// Register a domain's implementations without requiring it to name
    /// this program. The callback borrows only this home's registries.
    #[must_use]
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(
        mut self,
        bind: impl FnOnce(PartBuilder<'_, M>) -> PartBuilder<'_, M>,
    ) -> Self
    where
        P: worth_query_decl::Contains<M>,
    {
        bind(
            PartBuilder {
                bindings: &mut self.bindings,
                part: PhantomData,
            }
            .register_derived(),
        );
        self
    }
}

registrations! {
    // Typed declarations need no user-supplied closure. Visiting a part
    // again shares the registry keyed by its program-wide declaration.
    fn register_derived(mut self) -> Self {
        P::register_reductions(&mut self.bindings().producers.reductions);
        P::register_folds(&mut self.bindings().installed.recipes);
        self
    }

    /// Settle one row per reached path. Returning None prunes the subtree.
    #[must_use]
    pub fn produce_paths<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                crate::PathStep<'_, W>,
            ) -> Result<Option<crate::Reached<W>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::WorthPathProducer<
            Row: worth_query_decl::WorthSettledRow<Detail = worth_query_decl::NoDetail>,
        >,
        P: Declares<worth_query_decl::PathProducer, W>
            + Declares<worth_query_decl::Settled, W::Row>
            + Declares<Entity, W::Step>,
    {
        self.bindings().producers.paths::<W>(decide);
        self
    }

    /// Settles one row per pair whose index entries meet; `None` stores no
    /// row. `decide` sees one pair and learns of no other: a total over
    /// pairs is a reading, never a settled row.
    #[must_use]
    pub fn produce_pairs<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthPairProducer<Row: WorthSettledRow<Detail = NoDetail>>,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        // No pair spawns the detail node of a row without one.
        self.bindings().producers.pairs::<W>(decide, |_, _, _, _| {
            Err(ProducerStop::defect(ProducerDefect::InvalidEmission).into())
        });
        self
    }

    /// The same, plus one restricted payload `detail` computes from inputs of
    /// the payload's own policy. Its refusal is stored inside the payload, so
    /// a reader without that right cannot tell it ran.
    #[must_use]
    pub fn produce_pairs_with_detail<W>(
        mut self,
        decide: impl Fn(
                &mut ProducerReads<'_, W>,
                EndRef<W::Left>,
                EndRef<W::Right>,
            ) -> Result<Option<OpenOf<W::Row>>, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
        detail: impl Fn(&mut ProducerReads<'_, W::Detail>, EndRef<W::Left>, EndRef<W::Right>, &OpenOf<W::Row>) -> Result<DetailOf<W::Row>, Unproduced<DetailRefusalOf<W::Row>>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: WorthPairProducer,
        P: Declares<PairProducer, W> + Declares<Settled, W::Row>,
    {
        self.bindings().producers.pairs::<W>(decide, detail);
        self
    }

    /// Install a declared release for commit-time settlement on every subject.
    #[must_use]
    pub fn fold<F:worth_query_decl::WorthFold<Audience=worth_query_decl::ReleasedFold>>(mut self)->Self
    where P:Declares<worth_query_decl::Fold,F> {
        self.bindings().producers.fold::<F>();
        self
    }

    /// Registers `produce` as required producer `W`, settled over every
    /// row of its subject inside each commit that changes what it reads. Its
    /// refusal refuses that commit.
    #[must_use]
    pub fn produce<W>(
        mut self,
        produce: impl Fn(&mut ProducerReads<'_, W>, <W::Subject as WorthSubject>::Ref) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::SettledProducer<Door = worth_query_decl::Scalar>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().producers.register::<W>(produce);
        self
    }

    /// Install one pure calculation declared by `shares(Q)`. The function
    /// receives only its canonical input and the invoking settlement's work.
    /// Return deterministic refusals in Q::Output. A stop never supplies a value.
    #[must_use]
    pub fn shared_eval<Q: worth_query_decl::WorthShared>(
        mut self, evaluate: fn(&Q, &crate::Work) -> Result<Q::Output, ProducerStop>,
    ) -> Self {
        self.bindings().producers.register_shared::<Q>(evaluate);
        self
    }

    /// Registers a required producer returning both a scalar and the complete
    /// keyed set of its declared tables for each subject.
    #[must_use]
    pub fn produce_rows<W>(
        mut self,
        produce: impl Fn(
                &mut ProducerReads<'_, W>,
                <W::Subject as WorthSubject>::Ref,
                &mut crate::RowSet<W>,
            ) -> Result<W::Output, Unproduced<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        W: worth_query_decl::SettledProducer<Door = worth_query_decl::RowWriter>,
        P: Declares<Producer, W> + Declares<Entity, <W::Subject as WorthSubject>::Input>,
    {
        self.bindings().producers
            .register_rows::<W>(produce);
        self
    }

    /// Install the producer for one action's declared approval case.
    /// The callback receives only the declared reads, subject and canonical input.
    #[must_use]
    pub fn approval_case<A: Approves>(
        mut self,
        produce: impl for<'read> Fn(
            &crate::Confined<'read, P, A::Case>,
            crate::EntityId,
            &A,
        ) -> Result<crate::CaseOutput<'read, <A::Case as ApprovalCase>::Output>, Error>
            + Send + Sync + 'static,
    ) -> Self
    where
        P: Declares<Action, A> + 'static,
    {
        let cases = &mut self.bindings().installed.cases;
        let name = A::ACTION.name();
        let Some((_, decl)) = A::ACTION
            .approval_case()
            .filter(|(case, _)| *case == std::any::TypeId::of::<A::Case>())
        else {
            cases.invalid = Some(name);
            return self;
        };
        let run: crate::home::CaseProducer = Arc::new(move |core, view, action, slots, check| {
            let input = A::from_slots(slots)?;
            let fenced = crate::home::Fenced {
                posture: view.posture()?.into(),
                view: view.with_deadlines(None),
            };
            crate::PinnedSnapshot::<P>::side(core, fenced, view.audience().into())
                .evaluate_case(decl, action, slots, check, |reads, id| produce(reads, id, &input))
        });
        if cases.producers.insert(name, (A::ACTION, run)).is_some() {
            cases.invalid = Some(name);
        }
        self
    }

    /// Installs the one check of supplied answer `A`. It runs inside the
    /// commit that would land a value, whether a person or a job supplies it,
    /// and sees the question's own output, the value and the uploads bound to
    /// it, never a row or a clock. [`AnswerRejection::refused`] lands nothing
    /// and names the declared reason; charging `Work` lets a budget or a
    /// cancellation stop it, which refuses nothing and leaves the question open.
    /// Opening refuses a supplied answer with no check, or with two.
    ///
    /// [`AnswerRejection::refused`]: crate::AnswerRejection::refused
    #[must_use]
    pub fn admit_answer<A>(
        mut self,
        check: impl Fn(
                &worth_query_decl::QuestionOf<A>,
                &A::Value,
                &crate::UploadedParts<'_, A>,
                &crate::Work,
            ) -> Result<(), crate::AnswerRejection<worth_query_decl::RefusalOf<A>>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        A: worth_query_decl::WorthAnswer,
        P: Declares<Entity, A>,
    {
        self.bindings().installed.answers.register::<A>(check);
        self
    }

    /// Registers `handler` as what declared action `A` does each time a
    /// schedule defined with [`Draft::schedule`] fires it: one commit, as
    /// the principal that defined the schedule, writing only the rows `A`
    /// declares. Opening refuses a second handler for the same action,
    /// including one registered through another part.
    #[must_use]
    pub fn on_schedule<A>(
        mut self,
        handler: impl Fn(&mut Draft<'_, P, A>, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self
    where
        A: WorthAction<Basis = worth_query_decl::Latest>,
        P: Declares<Action, A> + 'static,
    {
        self.bindings().schedules.register::<P, A>(handler);
        self
    }
}

impl<P: WorthProgram> HomeBuilder<P> {
    /// Opens the home, recovering it if it was open before; refuses while
    /// a producer the program requires is not registered or a host-bound
    /// rule has no closure, before touching media, or when a
    /// schedule handler is registered for an action that requires an
    /// ability or a step-up.
    pub fn open(self) -> Result<(Home<P>, OpenReport), Error> {
        if self.recovery.is_some() {
            return Err(Error::unsupported(
                "recovery_source",
                "use an isolated open or restore",
            ));
        }
        self.bindings.schedules.admit()?;
        Home::open_with(
            self.source,
            self.config,
            (&self.bindings.producers, &self.bindings.rules),
            (self.bindings.schedules, self.bindings.installed),
            self.owner?,
        )
    }

    /// The implementations every door lowers the program with.
    fn bound(&self) -> (&ProducerRegistry, &RuleRegistry) {
        (&self.bindings.producers, &self.bindings.rules)
    }
}

impl<P: WorthProgram> HomeBuilder<P> {
    /// Enroll blank media or recover its existing import-only role.
    pub fn open_replica(self, site: crate::ReplicaSite) -> Result<crate::ReadReplica<P>, Error> {
        if self.owner?.is_some()
            || self.recovery.is_some()
            || !self.bindings.schedules.handlers.is_empty()
        {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let program = ProgramDecl::of::<P>()?;
        let lowered = backup::lower(
            &program,
            &P::authorization(),
            &self.config,
            (&self.bindings.producers, &self.bindings.rules),
        )?;
        let config = self
            .config
            .relational()
            .archive_program(program.name(), program.version());
        crate::ReadReplica::open(
            self.source,
            config,
            self.config.engine.id(),
            &program,
            lowered,
            site,
        )
    }
}

registrations! {
    /// Installs the one implementation of question `W`, reading only through
    /// the [`Confined`](crate::Confined) it is handed. An answer is reused
    /// until something it read, or the answer to a question it asked, moves.
    /// Change `W`'s version when the meaning of its answer changes. Opening
    /// refuses a declared question without an implementation, or with two,
    /// with [`Error::RecipeBinding`].
    #[must_use]
    pub fn recipe<W: worth_query_decl::WorthRecipe>(
        mut self,
        answer: impl Fn(&crate::Confined<'_, P, W>, &W::Question) -> Result<W::Output, crate::Demanded<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        P: Declares<Producer, W> + 'static,
    {
        let recipe = crate::read::installed::<P, W>(answer);
        self.bindings().installed.recipes.install(recipe);
        self
    }
}
