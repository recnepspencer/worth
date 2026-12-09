//! The home: the program lowered onto one relational home, the host's own
//! holder counts and close fence, and the handles every other subsystem
//! reaches the spine through.

mod governance;
mod storage;

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_relational::{HolderCensus, OpenReport};
use worth_store::{Media, MediaCounterSnapshot};
use worth_value::Timestamp;

pub use governance::{Governance, PrincipalId};
pub use storage::HomeStorage;

use crate::config::HomeConfig;
use crate::diagnostics::{Diagnostics, TransactionLog};
use crate::schema::Lowered;
use crate::Error;

/// Everything one open home shares across its sessions and snapshots.
pub(crate) struct Core {
    pub(crate) rel: worth_relational::Home,
    pub(crate) program: ProgramDecl,
    pub(crate) lowered: Lowered,
    pub(crate) config: HomeConfig,
    closing: AtomicBool,
    sessions: AtomicU64,
    /// Serializes read-modify-write of the host's home-wide records:
    /// branch names, history lines and bookmarks.
    pub(crate) records: Mutex<()>,
    pub(crate) transactions: Arc<Mutex<TransactionLog>>,
}

/// Counts one host session until dropped.
pub(crate) struct SessionHold {
    core: Arc<Core>,
}

impl Drop for SessionHold {
    fn drop(&mut self) {
        self.core.sessions.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Core {
    /// Counts a session first, then checks the fence, so a close that found
    /// no session can never race one in.
    pub(crate) fn hold_session(self: &Arc<Self>) -> Result<SessionHold, Error> {
        self.sessions.fetch_add(1, Ordering::SeqCst);
        let hold = SessionHold { core: self.clone() };
        match self.closing.load(Ordering::SeqCst) || self.rel.is_closing() {
            true => Err(Error::HomeClosed),
            false => Ok(hold),
        }
    }

    pub(crate) fn admit(&self) -> Result<(), Error> {
        match self.closing.load(Ordering::SeqCst) {
            true => Err(Error::HomeClosed),
            false => Ok(()),
        }
    }

    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.rel.clock()?)
    }

    fn census(&self) -> Result<HolderCensus, Error> {
        let mut census = self.rel.census()?;
        census.sessions += self.sessions.load(Ordering::SeqCst);
        Ok(census)
    }
}

/// One open home of program `P`. Cheap to clone; every clone shares the
/// same store, root and holders.
pub struct Home<P> {
    pub(crate) core: Arc<Core>,
    program: PhantomData<fn() -> P>,
}

impl<P> Clone for Home<P> {
    fn clone(&self) -> Self {
        Self::from_core(self.core.clone())
    }
}

impl<P> Home<P> {
    pub(crate) fn from_core(core: Arc<Core>) -> Self {
        Self {
            core,
            program: PhantomData,
        }
    }
}

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `media`, recovering it if it was open before. The
    /// program is assembled and checked, and every read and write is
    /// authorized by its declared authorization with every
    /// conflict-of-interest rule its relations declare
    /// ([`ProgramDecl::governed`]); there is no ungoverned door.
    pub fn open(
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error> {
        let program = P::declaration()?;
        Core::open(Arc::new(media), program, P::authorization(), config)
            .map(|(core, report)| (Self::from_core(core), report))
    }
}

impl Core {
    fn open(
        media: Arc<dyn Media>,
        program: ProgramDecl,
        authorization: worth_query_decl::BranchAuthorization,
        config: HomeConfig,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        let governed = program.governed(&authorization);
        let lowered = Lowered::lower(&program, governed.policy().clone(), config.transitions)?;
        check_queries(&program, &lowered)?;
        let (rel, report) = worth_relational::Home::open_shared(
            media,
            lowered.schema.clone(),
            config.relational(),
        )?;
        let core = Self {
            rel,
            program,
            lowered,
            config,
            closing: AtomicBool::new(false),
            sessions: AtomicU64::new(0),
            records: Mutex::new(()),
            transactions: Arc::new(Mutex::new(TransactionLog::new())),
        };
        Ok((Arc::new(core), report))
    }
}

/// A query may not compare, filter or order by a field kept in a side
/// aspect (a counter or a secret): its row position holds no value.
fn check_queries(program: &ProgramDecl, lowered: &Lowered) -> Result<(), Error> {
    for query in program.queries() {
        if query.authority().is_none() {
            return Err(Error::unsupported(
                query.name(),
                "a query declares `ability` or `public`",
            ));
        }
        let layout = lowered.layout(query.from())?;
        let filtered = program
            .query_filter(query.name())
            .map(|f| f.reads().to_vec())
            .unwrap_or_default();
        let read = (query.param_decls().iter().map(|p| p.field().index()))
            .chain(query.order_decls().iter().map(|o| o.field().index()))
            .chain(filtered);
        for field in read {
            if layout.side_of(field).is_some() {
                return Err(Error::unsupported(query.name(), "a query reads a Counter or secret field, kept in its own aspect; read it per row instead"));
            }
        }
    }
    Ok(())
}

impl<P> Home<P> {
    /// The home's clock now: the instant grant windows, live cutoffs and
    /// commit records are decided against.
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// The checked program this home runs.
    pub fn program(&self) -> &ProgramDecl {
        &self.core.program
    }

    /// The home's diagnostic feeds.
    pub fn diagnostics(&self) -> Diagnostics {
        Diagnostics::new(self.core.transactions.clone())
    }

    /// The home's storage: page cache, budget, blob reclamation and scrub.
    pub fn storage(&self) -> HomeStorage<'_> {
        HomeStorage::new(&self.core)
    }

    /// The home-wide governance plane: principals, groups, grants and
    /// branch protection. None of it rewinds with a branch.
    pub fn governance(&self) -> Governance<'_> {
        Governance::new(&self.core)
    }

    /// The live holders of this home, by role.
    pub fn census(&self) -> Result<HolderCensus, Error> {
        self.core.census()
    }

    /// Closes the home: raises the admission fence, refuses with the census
    /// while any holder is live (never abandoning one), and once none is,
    /// seals, checkpoints and closes it.
    pub fn close(&self) -> Result<(), Error> {
        self.core.closing.store(true, Ordering::SeqCst);
        let census = self.core.census()?;
        if census.sessions > 0 {
            return Err(Error::HoldersRemain(Box::new(census)));
        }
        Ok(self.core.rel.close()?)
    }

    /// Writes a checkpoint, so a reopen replays only what follows it.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        Ok(self.core.rel.checkpoint()?)
    }

    /// The media's operation counters since the home opened: syncs,
    /// writes and reads.
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.core.rel.store().media_counters()
    }
}
