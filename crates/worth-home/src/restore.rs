//! Replay to the exact source cut, then publish a single immutable child
//! checkpoint. No new incarnation, effect transition or branch movement.
use super::{
    archive::reconstruct, checkpoint, declarations::Declarations, effects, Home, HomeConfig,
    PrefixReport,
};
use worth_id::{CommitSeq, Derivation, Domain, HomeId, RecoveryEpoch, Stamp};
use worth_relational::DbRoot;
use worth_relational::Execution;
use worth_relational::HomePosture;
use worth_relational::{Error, Schema};
use worth_relational::{Pages, RowChange};
use worth_store::{
    DirectoryMode, PageRef, RecoveryLimits, RecoveryPoint, RecoveryReader, Store, StoreSource,
    VerifiedChain,
};

type Identity = (HomeId, [u8; 32], [u8; 32]);

fn isolation(
    config: &HomeConfig,
    (parent, deployment, release): Identity,
) -> Result<[u8; 32], Error> {
    if config.id() == parent {
        return Err(Error::EnvironmentForkSharesHome { home: parent });
    }
    config.check_release(deployment, release)?;
    Ok(Derivation::new(Domain::RecoveryLineage)
        .framed(b"isolated")
        .fixed(&crate::inventory::recovery_lineage(parent, deployment))
        .fixed(&release)
        .fixed(&config.id().to_bytes())
        .finish())
}

fn load(
    reader: RecoveryReader,
    roots: &[PageRef],
    home: HomeId,
    declarations: &Declarations,
    binding: [u8; 32],
) -> Result<(DbRoot, i64), Error> {
    let pages = Pages::recovering(reader);
    let (root, clock) = checkpoint::load(&pages, home, roots, declarations, Some(binding))?
        .ok_or(Error::Corrupt("missing isolated checkpoint"))?;
    crate::inventory::durable_main(&root)?;
    if HomePosture::of(&root.home_rows)? != HomePosture::FORK {
        return Err(Error::Corrupt("isolated home posture"));
    }
    Ok((root, clock))
}

/// What a restore does with access the archive withdraws after its point.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum LaterAuthority {
    /// Publish nothing while there is any.
    #[default]
    Refuse,
    /// Publish the point with those withdrawals made, so that the child
    /// opens nothing the point or the archive's end withholds. Publishes
    /// nothing while any of them is
    /// [inapplicable](crate::LaterRevocations::inapplicable).
    Apply,
    /// Publish the access as it stood at the point, if the inspection still
    /// reports exactly this.
    Acknowledge(Box<PrefixReport>),
}

impl LaterAuthority {
    /// The rows to write over the point, or `None` to publish nothing.
    fn admit(self, found: &PrefixReport, withdrawals: Vec<RowChange>) -> Option<Vec<RowChange>> {
        let later = found.later_revocations;
        match self {
            Self::Apply => (later.inapplicable == 0).then_some(withdrawals),
            Self::Acknowledge(read) => (later.is_empty() || *read == *found).then(Vec::new),
            Self::Refuse => later.is_empty().then(Vec::new),
        }
    }
}

/// What came of a restore.
pub enum Restored {
    Child(Box<Home>, PrefixReport),
    /// The archive withdraws access after the point, and the caller had not
    /// decided what to do about it or asked to apply what cannot be.
    /// Nothing reached the destination.
    RevokedLater(Box<PrefixReport>),
}

impl Home {
    pub fn restore(
        destination: StoreSource,
        schema: Schema,
        config: HomeConfig,
        identity: Identity,
        (chain, point, limits): (&VerifiedChain, RecoveryPoint, RecoveryLimits),
        later: LaterAuthority,
    ) -> Result<Restored, Error> {
        let binding = isolation(&config, identity)?;
        let (parent, deployment, release) = identity;
        if point.home() != parent {
            return Err(worth_store::Error::ForeignHome {
                expected: parent,
                found: point.home(),
            }
            .into());
        }
        let (mut root, report, withdrawals) =
            reconstruct(chain, point, parent, (deployment, release), &schema, limits)?;
        if let Some(parent) = root
            .branches
            .values()
            .find(|branch| branch.gesture.is_some())
        {
            return Err(Error::GestureActive(parent.id));
        }
        crate::inventory::durable_main(&root)?;
        let Some(changes) = later.admit(&report, withdrawals) else {
            return Ok(Restored::RevokedLater(Box::new(report)));
        };
        let active: Vec<_> = root
            .branches
            .values()
            .filter(|b| b.dispatches())
            .copied()
            .collect();
        for mut branch in active {
            branch.execution = Execution::Inert;
            root.branches.insert(branch.id, branch);
        }
        let epoch = point.epoch().unwrap_or(chain.base().receipt().cut.epoch);
        let floor = Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(point.lsn()));
        effects::prepare_child(&mut root, &config, floor, changes)?;
        let declarations = Declarations::installed(&schema)?;
        let (store, _) = Store::open_above(destination, config.storage.clone(), floor)?;
        let top = checkpoint::seed(
            &store,
            Some(binding),
            (&root, report.authority_floor),
            chain.blobs(),
            &declarations,
        )?;
        let (root, clock) = load(
            store.checkpoint_reader()?,
            &[top],
            config.id(),
            &declarations,
            binding,
        )?;
        let incarnation = root.incarnation.get();
        let child = Self::assemble(
            store,
            schema,
            config,
            declarations,
            (root, incarnation),
            clock,
        )?;
        Ok(Restored::Child(Box::new(child), report))
    }

    pub fn open_isolated(
        source: StoreSource,
        schema: Schema,
        config: HomeConfig,
        identity: Identity,
    ) -> Result<Self, Error> {
        let binding = isolation(&config, identity)?;
        let declarations = Declarations::installed(&schema)?;
        if matches!(source, StoreSource::Directory(_, DirectoryMode::CreateOnly)) {
            return Err(Error::Schema("isolated reopen requires existing media"));
        }
        let (store, (root, clock)) =
            Store::open_admitted(source, config.storage.clone(), |reader, roots, records| {
                if !records.is_empty() || reader.archive_after().is_some() {
                    return Err(Error::Corrupt("unexpected isolated journal"));
                }
                load(reader, roots, config.id(), &declarations, binding)
            })?;
        let incarnation = root.incarnation.get();
        Self::assemble(
            store,
            schema,
            config,
            declarations,
            (root, incarnation),
            clock,
        )
    }
}
