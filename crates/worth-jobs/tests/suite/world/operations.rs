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
        let builder = Home::<Desk>::builder(media, configure(config(HOME, &clock)));
        Self::opened(clock, disk, builder)
    }

    /// The world of a new home `builder` opens.
    pub fn opened(
        clock: Arc<ManualClock>,
        disk: RamDisk,
        builder: HomeBuilder<Desk>,
    ) -> Test<Self> {
        let hold = Hold::default();
        let (home, _) = checked(builder, &hold).open()?;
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
        })
    }

    /// Crashes the home and opens it again, with a new recovery epoch.
    pub fn crash_and_reopen(self) -> Test<Self> {
        self.reopened(|w, home| {
            drop(home);
            w.disk.crash();
            Ok(Home::<Desk>::builder(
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
            Ok(Home::<Desk>::builder(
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
        } = self;
        drop(jobs);
        let remains = Remains {
            clock: &clock,
            disk: &disk,
        };
        let (home, _) = checked(next(remains, home)?, &hold).open()?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        Ok(Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
            hold,
        })
    }

    pub fn advance(&self, by: Duration) -> Test {
        Ok(self.clock.advance(by)?)
    }

    /// Ana asks for a rendering of quote `quote`, dispatched on `authority`.
    pub fn request(&self, quote: u64, authority: JobAuthority) -> Test<JobId> {
        let options = JobOptions {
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
            grant: self.home.governance().grant_id(b"bot<-ana"),
            target: GrantTarget::Scope(SCOPE),
        }
    }

    /// A manual worker serving renderings, and where its leases arrive.
    pub fn worker(&self) -> Test<(HomeWorker<'static, Desk>, Receiver<LeasedJob<Render>>)> {
        let (sent, leases) = mpsc::channel();
        let worker = self
            .jobs
            .serve::<Render>(self.home.worker(), move |leased| {
                sent.send(leased).map_err(|_| Error::InvalidConfig)
            })?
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
