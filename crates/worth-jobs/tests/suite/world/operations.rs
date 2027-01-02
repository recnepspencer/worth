use super::*;

impl World {
    pub fn new() -> Test<Self> {
        Self::crashing(worth_store::FaultPlan::none())
    }

    /// A world whose storage crashes where `plan` says.
    pub fn crashing(plan: worth_store::FaultPlan) -> Test<Self> {
        Self::with(plan, |config| config)
    }

    /// As [`World::crashing`], opened as `configure` leaves its config.
    pub fn with(
        plan: worth_store::FaultPlan,
        configure: impl FnOnce(HomeConfig) -> HomeConfig,
    ) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let disk = RamDisk::new();
        let media = RamMedia::with_faults(&disk, plan);
        let builder =
            worth_query_open::HomeBuilder::<Desk>::new(media, configure(config(HOME, &clock)));
        Self::opened(clock, disk, builder)
    }

    /// The world of a new home `builder` opens.
    pub fn opened(
        clock: Arc<ManualClock>,
        disk: RamDisk,
        builder: HomeBuilder<Desk>,
    ) -> Test<Self> {
        let hold = Hold::default();
        let hooks = DeskHooks::default();
        let (home, _) = checked(builder, &hold)
            .bind_recipe::<FieldBytes>(FieldBytes::evaluate)
            .provide_from(JobDispatcher::open)
            .provide(hooks.clone())
            .open()?;
        let custody = Custody::new()?;
        let people = enroll(&home)?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        Ok(Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
            hold,
            hooks,
        })
    }

    /// Crashes the home and opens it again, with a new recovery epoch.
    pub fn crash_and_reopen(self) -> Test<Self> {
        self.reopened(|w, home| {
            drop(home);
            w.disk.crash();
            Ok(worth_query_open::HomeBuilder::<Desk>::new(
                RamMedia::new(w.disk),
                config(HOME, w.clock),
            ))
        })
    }

    /// Closes the home, lets `change` at what it stored, and opens it again.
    pub fn changed(self, change: impl FnOnce(&RamDisk, HomeConfig) -> Test) -> Test<Self> {
        self.reopened(|w, home| {
            home.close()?;
            drop(home);
            change(w.disk, config(HOME, w.clock))?;
            Ok(worth_query_open::HomeBuilder::<Desk>::new(
                RamMedia::new(w.disk),
                config(HOME, w.clock),
            ))
        })
    }

    /// The same desk over the home `next` builds once this one is gone.
    pub fn reopened(
        self,
        next: impl FnOnce(Remains<'_>, Home<Desk>) -> Test<HomeBuilder<Desk>>,
    ) -> Test<Self> {
        let Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
            hold,
            hooks,
        } = self;
        drop(jobs);
        let remains = Remains {
            clock: &clock,
            disk: &disk,
        };
        let (home, _) = checked(next(remains, home)?, &hold)
            .bind_recipe::<FieldBytes>(FieldBytes::evaluate)
            .provide_from(JobDispatcher::open)
            .provide(hooks.clone())
            .open()?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        Ok(Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
            hold,
            hooks,
        })
    }

    pub fn advance(&self, by: Duration) -> Test {
        Ok(self.clock.advance(by)?)
    }

    /// Ana asks for a rendering of quote `quote`, dispatched on `authority`.
    pub fn request(&self, quote: u64, authority: JobAuthority) -> Test<JobId> {
        let options = JobOptions {
            deadline: None,
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        self.request_with(quote, options)
    }

    pub fn request_with(&self, quote: u64, options: JobOptions) -> Test<JobId> {
        Ok(self.ask::<Render>(Quote::of(quote), options)?.1)
    }

    /// Ana's question of kind `J` about `quote`, on `MAIN`.
    pub fn ask<J: Asks>(
        &self,
        quote: Quote,
        options: JobOptions,
    ) -> Test<(EntityRef<J::Answer>, JobId)> {
        let ana = self.home.session(self.people.ana)?;
        Ok(J::ask(&self.jobs, &ana, quoted(&ana, quote)?, options)?)
    }

    pub fn workload(&self) -> JobAuthority {
        JobAuthority::Workload(self.people.robot)
    }

    pub fn delegated(&self) -> JobAuthority {
        JobAuthority::Delegated {
            agent: self.people.bot,
            grant: worth_query_host::grant_named(b"bot<-ana"),
            target: GrantTarget::Scope(SCOPE),
        }
    }

    /// A manual worker serving renderings, and where its leases arrive.
    pub fn worker(&self) -> Test<(HomeWorker<'static, Desk>, Receiver<LeasedJob<Render>>)> {
        let (sent, leases) = mpsc::channel();
        let worker = self
            .jobs
            .serve::<Render>(
                worth_query_ops::HomeWorkerBuilder::new(&self.home),
                move |leased| sent.send(leased).map_err(|_| Error::InvalidConfig),
            )?
            .on_error(|error| {
                use std::io::Write;
                let _written = writeln!(std::io::stderr(), "worker failed: {error}");
                FAILURES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
            .build()?;
        Ok((worker, leases))
    }

    /// Stop on the first reissue, even if a prompt probe would also
    /// expire the second lease within the original wait bound.
    pub fn pump_to_retry(
        &self,
        worker: &mut HomeWorker<'static, Desk>,
        job: JobId,
        span: Duration,
    ) -> Test {
        let viewer = self.home.session(self.people.ana)?;
        self.pump_until(worker, span, || {
            matches!(
                self.jobs.status(&viewer, job),
                Ok(worth_jobs::JobStatus::Running { attempt: 2, .. })
            )
        })
        .map(drop)
    }

    /// Runs `worker` through every wake within `span` of now, moving the
    /// clock to each in turn and ending at `span`.
    pub fn pump(&self, worker: &mut HomeWorker<'static, Desk>, span: Duration) -> Test {
        self.pump_until(worker, span, || false).map(|_| ())
    }

    /// As [`World::pump`], but stops at the first wake after which `done`
    /// holds, and answers whether it did.
    pub fn pump_until(
        &self,
        worker: &mut HomeWorker<'static, Desk>,
        span: Duration,
        mut done: impl FnMut() -> bool,
    ) -> Test<bool> {
        let end = self.now()?.saturating_add(Timestamp::whole_micros(span)?);
        loop {
            worker.drain_due()?;
            if FAILURES.load(std::sync::atomic::Ordering::SeqCst) != 0 {
                return Err("a worker failed".into());
            }
            if done() {
                return Ok(true);
            }
            let next = worker
                .next_wake()
                .map(|at| at.get())
                .unwrap_or(end)
                .min(end);
            let now = self.now()?;
            if next > now {
                self.clock.advance(Duration::from_micros(next - now))?;
                worker.wake();
            } else if now >= end {
                return Ok(false);
            }
        }
    }

    pub fn now(&self) -> Test<u64> {
        Ok(u64::try_from(self.home.clock()?.unix_micros())?)
    }

    /// How many renderings came back to `MAIN`, whether or not the question
    /// they answered still stands.
    pub fn renderings(&self) -> Test<usize> {
        Ok(rendered(&self.home.session(self.people.reader)?)?.len())
    }
}

impl Quote {
    /// Quote `number`, asking a solver for tiles `number` and the next.
    pub fn of(number: u64) -> Self {
        Self {
            number,
            wanted: vec![number, number + 1].into(),
            until: None,
            first: None,
            second: None,
            sealed: None,
            source: None,
        }
    }
}

/// The desk's row of `quote`, filed once under everything it says.
pub(in super::super) fn quoted(session: &Session<Desk>, quote: Quote) -> Test<EntityRef<Quote>> {
    let refs = [quote.first, quote.second].map(|file| file.map(|file| file.id()));
    let named = (
        quote.number,
        quote.sealed.map(|file| file.id()),
        quote.until,
    );
    let key = BoundedString::<4096>::new(format!("{named:?}{refs:?}{:?}", quote.wanted.tiles))?;
    let row = EntityRef::keyed(SCOPE, &QuoteKey(key.clone()))?;
    if session.pin()?.exists(row)? {
        return Ok(row);
    }
    let acted = session.act(FileQuote {
        key,
        number: quote.number,
        wanted: quote.wanted,
        until: quote.until,
        first: quote.first,
        second: quote.second,
        sealed: quote.sealed,
    })?;
    Ok(acted)
}

/// A kind asked about a quote.
pub trait Asks: WorthJob {
    /// Asks its question about `quote` as `session` and dispatches it.
    fn ask(
        jobs: &JobHost<Desk>,
        session: &Session<Desk>,
        quote: EntityRef<Quote>,
        options: JobOptions,
    ) -> Result<(EntityRef<Self::Answer>, JobId), Error>;
}

macro_rules! asks {
    ($($kind:ident),*) => {$(
        impl Asks for $kind {
            fn ask(
                _jobs: &JobHost<Desk>,
                session: &Session<Desk>,
                quote: EntityRef<Quote>,
                options: JobOptions,
            ) -> Result<(EntityRef<Self::Answer>, JobId), Error> {
                let plan = session.plan(RequestJob {
                        quote,
                        kind: DeskJobKind::$kind,
                        authority: DeskAuthority::from_authority(options.authority)?,
                        timeout_secs: options.timeout.as_secs(),
                        timeout_nanos: options.timeout.subsec_nanos(),
                        deadline: options.deadline,
                        max_attempts: options.max_attempts,
                    }).map_err(worth_query_host::Error::from)?;
                let (row_id,job)=session.execute_checked(&plan,None,|_|Ok::<(),Error>(()))?;
                let row = EntityRef::new(worth_query_decl::EntityId::from_le_bytes(row_id.0)).map_err(worth_query_host::Error::from)?;
                Ok((row, job))
            }
        }
    )*};
}

asks!(
    Render,
    Unlimited,
    Proof,
    Extract,
    Import,
    Single,
    Solve,
    ImportField,
    Export,
    Archive
);

/// The page count of every rendering that came back to `session`'s branch,
/// whether or not the question it answered still stands.
pub(in super::super) fn rendered(session: &Session<Desk>) -> Test<Vec<u32>> {
    let pin = session.pin()?;
    let mut pages = Vec::new();
    for row in pin.query_all(Renderings)?.rows() {
        match pin.standing(row.id()?)? {
            Some(Standing::Current { value, .. }) => pages.push(value),
            Some(Standing::Retired { historical, .. }) => pages.extend(historical),
            Some(Standing::Open | Standing::Expired { .. }) | None => {}
        }
    }
    pages.sort_unstable();
    Ok(pages)
}

/// Ana and the robot hold rights on the scope's rows; the bot holds them
/// only through Ana's delegable grant. Each also holds `MAIN` itself, to
/// enter it, commit to it and keep job records there.
fn enroll(home: &Home<Desk>) -> Test<People> {
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let mut enrolled = Vec::new();
    for name in ["ana", "bot", "robot", "reader"] {
        let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
        let main = format!("{name}@main");
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(main.as_bytes()),
                who,
                branch,
                GrantTarget::Branch(MAIN),
            ))
        })?;
        enrolled.push(who);
    }
    let [ana, bot, robot, reader] = enrolled[..] else {
        return Err("four principals".into());
    };
    let scope = GrantTarget::Scope(SCOPE);
    home.govern(|tx| {
        tx.grant(&Grant::allow(worth_query_host::grant_named(b"ana"), ana, rows, scope).delegable())
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"robot"),
            robot,
            rows,
            scope,
        ))
    })?;
    let reads = Rights::of(&[Ability::Read]);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"reader"),
            reader,
            reads,
            scope,
        ))
    })?;
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(worth_query_host::grant_named(b"bot<-ana"), bot, rows, scope)
                .delegated_from(worth_query_host::grant_named(b"ana")),
        )
    })?;
    Ok(People {
        ana,
        bot,
        robot,
        reader,
    })
}
