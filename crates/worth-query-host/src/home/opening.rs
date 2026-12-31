use super::{
    observed, Arc, AtomicU64, Core, Error, HomeConfig, InitialOwner, Installed, Lowered, Media,
    MemoStore, Mutex, Occupancy, OpenReport, ProgramDecl, SettlementBindings, StoreSource,
};

impl HomeConfig {
    pub(crate) fn lower<P: worth_query_decl::WorthProgram>(
        &self,
        bound: &SettlementBindings,
        installed: Option<&mut Installed>,
    ) -> Result<(ProgramDecl, Lowered), Error> {
        bound.finish_governed::<P, Error>(self.transitions, |program| {
            if let Some(installed) = installed {
                installed.admit(program)?;
            }
            self.check(program)
        })
    }
}

impl Core {
    pub(super) fn environment_fork(
        &self,
        media: Arc<dyn Media>,
        config: HomeConfig,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        self.require_open()?;
        config.check(&self.program)?;
        if config.transitions != self.config.transitions {
            return Err(Error::unsupported(
                "environment_fork",
                "the fork shares the program's transition policy",
            ));
        }
        let (rel, report) = self.rel.environment_fork(media, config.relational())?;
        let core = Core::attach(
            rel,
            self.program.clone(),
            self.lowered.clone(),
            config,
            self.installed.clone(),
        )?;
        Ok((core, report))
    }
    pub(super) fn open(
        source: StoreSource,
        program: ProgramDecl,
        lowered: Lowered,
        config: HomeConfig,
        installed: Installed,
        owner: Option<InitialOwner>,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        let (rel, report) = worth_home::Home::open_from(
            source,
            lowered.schema().clone(),
            config
                .relational()
                .archive_program(program.name(), program.version()),
            owner,
        )?;
        Ok((
            Self::attach(rel, program, Arc::new(lowered), config, installed)?,
            report,
        ))
    }

    pub(crate) fn attach(
        rel: worth_home::Home,
        program: ProgramDecl,
        lowered: Arc<Lowered>,
        config: HomeConfig,
        installed: Installed,
    ) -> Result<Arc<Self>, Error> {
        let readings = Arc::default();
        let core = Self {
            replica: Mutex::default(),
            released_rows: AtomicU64::default(),
            observations: observed::Channels::new(program.parts().observed),
            readings: Arc::clone(&readings),
            memo: Arc::new(Mutex::new(MemoStore::new(
                *config.engine.memo_policy(),
                rel.readings(),
                readings,
            ))),
            ticking: Mutex::default(),
            worker_schedules: Mutex::default(),
            standing_bindings: Mutex::default(),
            rel,
            program,
            lowered,
            config,
            installed,
            occupied: Occupancy::default(),
        };
        // The main branch is born with the protection the program's rules
        // declare for "main"; an administrator's later change stands.
        core.initialize_main()?;
        let core = Arc::new(core);
        core.install_families()?;
        Ok(core)
    }

    fn initialize_main(&self) -> Result<(), Error> {
        let protection = self.program.protection_for("main");
        if protection != worth_authz::BranchProtection::open() {
            self.rel.initialize_main(protection)?;
        }
        Ok(())
    }
}
