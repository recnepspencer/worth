use super::*;

/// The total an unpublished head shows.
pub(super) fn previewed<P: WorthProgram + Declares<Producer, Total>>(
    head: &PreviewSnapshot<'_, P>,
    ids: &[Id],
) -> Result<i64, Error> {
    head.once::<Total>(Totalled::Areas(ids.to_vec()))
}

/// The same total from the producer that may decline it.
pub(super) fn appraised(home: &Home<Mill>, pin: &PinnedSnapshot<Mill>, ids: &[Id]) -> i64 {
    let asked = Appraising {
        blanks: ids.to_vec(),
        declined: false,
    };
    taken(home.persist::<Appraise>(pin, &asked).unwrap())
}

/// A home whose main is open, with a branch to land from.
pub(super) struct World<P: worth_query_decl::lowering::ProgramScope = Mill> {
    pub(super) disk: RamDisk,
    pub(super) home: Home<P>,
    pub(super) maker: Session<P>,
    pub(super) ids: Vec<Id>,
    pub(super) work: BranchId,
    pub(super) ran: Ran,
}

impl World {
    pub(super) fn new() -> Self {
        Self::with(config())
    }

    /// The total a merge of the work branch would show, with what ran.
    pub(super) fn review(&self) -> (i64, Vec<usize>) {
        let review = self
            .maker
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(self.work))
            .unwrap();
        let total = review.with_candidate(|head| previewed(head, &self.ids));
        (total.unwrap(), self.ran.take())
    }
}

impl<P: Floor> World<P>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    pub(super) fn with(config: HomeConfig) -> Self {
        let disk = RamDisk::new();
        let ran = Ran::default();
        let home = open::<P>(&disk, config, &ran);
        let maker = session(&home, "maker");
        let ids = seeded(&home, || blanks(&maker));
        ran.ids.set(ids.clone()).unwrap();
        let work = maker.branches().create("work").unwrap();
        Self {
            disk,
            home,
            maker,
            ids,
            work,
            ran,
        }
    }

    /// The total as a reader of the head saves it, with what ran for it.
    pub(super) fn read(&self) -> (i64, Vec<usize>) {
        let total = P::saved(&self.home, &self.maker.pin().unwrap(), &self.ids);
        (total, self.ran.take())
    }

    pub(super) fn merge(&self) {
        let branches = self.maker.branches();
        branches.merge_branch(self.work, None, None).unwrap();
    }

    pub(super) fn set(&self, branch: BranchId, at: usize, side: i64) {
        cut(
            &self.maker,
            branch,
            vec![CutOp::SetBlankSide {
                blank: self.ids[at],
                side,
            }],
        );
    }

    /// The home closed and opened again, with nothing of it in memory.
    pub(super) fn reopened<Q: Floor>(self) -> World<Q>
    where
        Q::Parts: worth_query_open::InstallParts<Q>,
    {
        let Self {
            disk,
            home,
            maker,
            ids,
            work,
            ..
        } = self;
        let who = maker.principal();
        drop(maker);
        home.close().unwrap();
        drop(home);
        World::found(disk, who, ids, work)
    }

    /// The home on `disk` as `who` finds it.
    pub(super) fn found(disk: RamDisk, who: EntityId, ids: Vec<Id>, work: BranchId) -> Self {
        let ran = Ran::default();
        ran.ids.set(ids.clone()).unwrap();
        let home = open::<P>(&disk, config(), &ran);
        let maker = home.session(who).unwrap();
        Self {
            disk,
            home,
            maker,
            ids,
            work,
            ran,
        }
    }
}

/// Two sides changed on either side of a merge, reviewed and then landed.
pub(super) fn merged(w: &World) -> (i64, Vec<usize>) {
    w.set(MAIN, 1, 20);
    w.set(w.work, 0, 10);
    let shown = w.review();
    w.merge();
    shown
}
