use super::*;

impl<P> Home<P> {
    /// The home's clock now: the instant grant windows, live cutoffs and
    /// commit records are decided against.
    #[inline]
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// The id this home was opened under. A fork or restored child has another.
    #[inline]
    pub fn home_id(&self) -> worth_id::HomeId {
        self.core.rel.home_id()
    }

    /// The recovery epoch this open stamps under. Every reopen begins a later one.
    #[inline]
    pub fn recovery_epoch(&self) -> worth_id::RecoveryEpoch {
        self.core.rel.epoch()
    }

    /// The checked program this home runs.
    #[inline]
    pub fn program(&self) -> &ProgramDecl {
        &self.core.program
    }

    /// The home's storage: page cache, budget, blob reclamation and scrub.
    #[inline]
    pub fn storage(&self) -> HomeStorage<'_>
    where
        P: WorthProgram,
    {
        HomeStorage::new(&self.core)
    }

    /// The home-wide governance plane: principals, groups, grants and
    /// branch protection. None of it rewinds with a branch.
    #[inline]
    pub fn governance(&self) -> Governance<'_>
    where
        P: WorthProgram,
    {
        Governance::new(&self.core)
    }

    /// What the tier-two memo holds and has reused since the home opened.
    #[inline]
    pub fn memo_stats(&self) -> Result<MemoStats, Error> {
        Ok(self.core.memo.lock()?.stats())
    }

    /// Stop selected producer measurements and discard their counters.
    /// The resident memo and its lifetime totals are unchanged.
    #[inline]
    pub fn reset_producer_stats(&self) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.core.reset_producer_stats()
    }

    /// The live holders of this home, by role.
    #[inline]
    pub fn census(&self) -> Result<HolderCensus, Error> {
        Ok(self.core.rel.census()?)
    }

    /// Closes the home: the first call raises the spine's admission fence,
    /// so no session, snapshot, gesture, upload or commit is admitted from
    /// then on; it refuses with the census while any holder is live (never
    /// abandoning one), and once none is, discards every memory-only branch
    /// whose protection does not forbid deleting it, with its name and any
    /// history line or bookmark it is, then seals, checkpoints and closes
    /// the home.
    #[inline]
    pub fn close(&self) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.close()?)
    }

    /// Writes a checkpoint, so a reopen replays only what follows it.
    #[inline]
    pub fn checkpoint(&self) -> Result<u64, Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.checkpoint()?)
    }

    /// Durably advances the on-disk `durable_tail` floor to the synced WAL tip.
    /// Call before opening an external read-only snapshot when configured with
    /// [`crate::TailFence::WalDurable`].
    #[inline]
    pub fn fence_tail(&self) -> Result<u64, Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.fence_tail()?)
    }

    /// The media's operation counters since the home opened: syncs,
    /// writes and reads.
    #[inline]
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.core.rel.media_counters()
    }
}

impl crate::home::Core {
    fn reset_producer_stats(self: &std::sync::Arc<Self>) -> Result<(), Error> {
        self.memo.lock()?.samples = crate::memo::Samples::new();
        self.rel.schema().reset_settlement_stats();
        Ok(())
    }
}
