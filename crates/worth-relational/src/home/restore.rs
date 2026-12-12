//! Replay to the exact source cut, then publish a single immutable child
//! checkpoint. No new incarnation, effect transition or branch movement.
use super::{
    archive::reconstruct, backup, checkpoint, declarations::Declarations, effects, Home,
    HomeConfig, PrefixReport,
};
use crate::commit::{DbRoot, MAIN};
use crate::git::Execution;
use crate::pages::Pages;
use crate::rows::HomePosture;
use crate::{Error, Schema};
use worth_id::{CommitSeq, Derivation, Domain, HomeId, RecoveryEpoch, Stamp};
use worth_store::{
    DirectoryMode, PageRef, RecoveryLimits, RecoveryPoint, RecoveryReader, Store, StoreSource,
    VerifiedChain,
};

type Identity = (HomeId, [u8; 32], [u8; 32]);

fn isolation(
    config: &HomeConfig,
    (parent, deployment, release): Identity,
    point: RecoveryPoint,
) -> Result<[u8; 32], Error> {
    if config.home == parent {
        return Err(Error::EnvironmentForkSharesHome { home: parent });
    }
    config.check_release(deployment, release)?;
    Ok(Derivation::new(Domain::RecoveryLineage)
        .framed(b"isolated")
        .fixed(&backup::recovery_lineage(parent, deployment))
        .fixed(&release)
        .fixed(&config.home.to_bytes())
        .fixed(&point.home().to_bytes())
        .fixed(&point.base().to_bytes())
        .fixed(&[u8::from(point.archive_id().is_some())])
        .fixed(&point.archive_id().unwrap_or_default())
        .u64(point.lsn())
        .u64(u64::from(point.epoch().unwrap_or_default()))
        .fixed(&point.prefix_digest())
        .finish())
}

fn load(
    reader: RecoveryReader,
    roots: &[PageRef],
    home: HomeId,
    declarations: Declarations,
    binding: [u8; 32],
) -> Result<(DbRoot, i64), Error> {
    let pages = Pages::recovering(reader);
    let (root, clock) = checkpoint::load(&pages, home, roots, declarations, Some(binding))?
        .ok_or(Error::Corrupt("missing isolated checkpoint"))?;
    backup::durable_main(&root)?;
    if HomePosture::of(&root.home_rows)? != HomePosture::FORK {
        return Err(Error::Corrupt("isolated home posture"));
    }
    Ok((root, clock))
}

impl Home {
    pub fn restore(
        destination: StoreSource,
        schema: Schema,
        config: HomeConfig,
        identity: Identity,
        (chain, point, limits): (&VerifiedChain, RecoveryPoint, RecoveryLimits),
    ) -> Result<(Self, PrefixReport), Error> {
        let binding = isolation(&config, identity, point)?;
        let (parent, deployment, release) = identity;
        if point.home() != parent {
            return Err(worth_store::Error::ForeignHome {
                expected: parent,
                found: point.home(),
            }
            .into());
        }
        let (mut root, report) =
            reconstruct(chain, point, parent, (deployment, release), &schema, limits)?;
        if let Some(parent) = root
            .branches
            .values()
            .find(|branch| branch.gesture.is_some())
        {
            return Err(Error::GestureActive(parent.id));
        }
        backup::durable_main(&root)?;
        let mut main = *root.reference(MAIN)?;
        main.execution = Execution::Inert;
        root.branches.insert(MAIN, main);
        effects::prepare_child(&mut root, &config, Vec::new())?;
        let declarations = Declarations::installed(&schema)?;
        let epoch = point.epoch().unwrap_or(chain.base().receipt().cut.epoch);
        let floor = Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(point.lsn()));
        let (store, _) = Store::open_above(destination, config.store(), floor)?;
        let top = checkpoint::seed(
            &store,
            Some(binding),
            (&root, report.authority_floor),
            chain.blobs(),
            declarations,
        )?;
        let (root, clock) = load(
            store.checkpoint_reader()?,
            &[top],
            config.home,
            declarations,
            binding,
        )?;
        let child = Self::assemble(
            store,
            schema,
            config,
            declarations,
            root,
            (point.lsn(), clock),
        )?;
        Ok((child, report))
    }

    pub fn open_isolated(
        source: StoreSource,
        schema: Schema,
        config: HomeConfig,
        identity: Identity,
        point: RecoveryPoint,
    ) -> Result<Self, Error> {
        let binding = isolation(&config, identity, point)?;
        let declarations = Declarations::installed(&schema)?;
        if matches!(source, StoreSource::Directory(_, DirectoryMode::CreateOnly)) {
            return Err(Error::Schema("isolated reopen requires existing media"));
        }
        let (store, (root, clock)) =
            Store::open_admitted(source, config.store(), |reader, roots, records| {
                if !records.is_empty() || reader.archive_after().is_some() {
                    return Err(Error::Corrupt("unexpected isolated journal"));
                }
                load(reader, roots, config.home, declarations, binding)
            })?;
        let last = store.last_lsn().get();
        Self::assemble(store, schema, config, declarations, root, (last, clock))
    }
}
