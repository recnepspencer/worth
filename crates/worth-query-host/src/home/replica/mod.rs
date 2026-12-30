//! Operator handles. Public transport methods carry authenticated protocol
//! messages only. A status report confers no authority to answer a reader.
mod read;
mod source;
use super::{backup, Core, Home};
use crate::schema::Lowered;
use crate::{
    Ability, Error, GrantTarget, HomeId, PrincipalId, ReplicaPoint, ReplicaStatus, ScopeKey, MAIN,
};
pub use read::ReplicaConnection;
pub(crate) use source::Routes;
use std::{marker::PhantomData, sync::Arc};
use worth_home::Replica;
use worth_id::{derive, Domain};
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_relational::Reader;
use worth_store::{ReplicaBinding, ReplicaResume, ReplicaTransfer, StoreSource};

type Digest = [u8; 32];

/// Trusted deployment inputs. Use a separate random 32-byte channel key
/// for each member generation and pin both leaf certificates.
#[derive(Clone)]
pub struct ReplicaSite {
    deployment: Digest,
    member: Digest,
    generation: u64,
    key: Arc<zeroize::Zeroizing<Digest>>,
    source: Digest,
    destination: Arc<[u8]>,
    ability: Ability,
}
impl ReplicaSite {
    pub fn new(
        deployment: Digest,
        member: Digest,
        generation: u64,
        ability: Ability,
        key: Digest,
        (source, destination): (&[u8], &[u8]),
    ) -> Result<Self, Error> {
        if source.is_empty()
            || destination.is_empty()
            || source == destination
            || generation == 0
            || key == [0; 32]
            || !matches!(ability, Ability::Custom(_))
        {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        Ok(Self {
            deployment,
            member,
            generation,
            ability,
            key: Arc::new(zeroize::Zeroizing::new(key)),
            source: Self::pin(source),
            destination: destination.into(),
        })
    }
    fn pin(der: &[u8]) -> Digest {
        derive(Domain::RecoveryLineage, &[b"replica peer", der])
    }
    pub fn matches_source(&self, der: &[u8]) -> bool {
        self.source == Self::pin(der)
    }
    pub fn destination_certificate(&self) -> &[u8] {
        &self.destination
    }
    pub fn challenge(&self) -> Result<Digest, Error> {
        use crate::{KeyProvider, LocalKmsProvider};
        let mut nonce = [0; 32];
        LocalKmsProvider::from_master_key(**self.key).fill_random(&mut nonce)?;
        Ok(nonce)
    }
    /// The Home grant scope is independent of branch or data scopes.
    pub fn target(&self, home: HomeId) -> GrantTarget {
        GrantTarget::Scope(ScopeKey::__from_raw_storage(
            worth_id::Derivation::new(Domain::RecoveryLineage)
                .framed(b"replication grant")
                .fixed(&home.to_bytes())
                .fixed(&self.member)
                .word()
                | (1 << 63),
        ))
    }
    fn bind(&self, home: HomeId, program: &ProgramDecl) -> Result<ReplicaBinding, Error> {
        let Ability::Custom(replicate) = self.ability else {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        };
        if !program.parts().abilities.iter().any(|set| {
            set.abilities()
                .any(|(id, name)| id == replicate && name == "replicate")
        }) {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        let release = backup::release(program, self.deployment);
        let lineage = worth_home::recovery_lineage(home, self.deployment);
        let channel = derive(
            Domain::RecoveryLineage,
            &[
                b"worth/1 WAL source to read replica",
                &home.to_bytes(),
                &lineage,
                &release,
                &self.member,
                &self.generation.to_be_bytes(),
                &self.source,
                &Self::pin(&self.destination),
                &replicate.get().to_le_bytes(),
                self.key.as_ref().as_ref(),
            ],
        );
        Ok(ReplicaBinding {
            lineage,
            release,
            member: self.member,
            generation: self.generation,
            channel,
            authority: Replica::authority(&self.key),
        })
    }
    fn import_tag(&self, channel: Digest, token: Digest, data: &[u8]) -> Digest {
        derive(
            Domain::RecoveryRange,
            &[
                b"import",
                self.key.as_ref().as_ref(),
                &channel,
                &token,
                data,
            ],
        )
    }
    fn tag(&self, domain: &[u8], channel: &Digest, data: &[u8]) -> Digest {
        derive(
            Domain::RecoveryRange,
            &[domain, self.key.as_ref().as_ref(), channel, data],
        )
    }
    pub fn connection(channel: Digest, client: Digest, server: Digest) -> Digest {
        Replica::connection(channel, client, server)
    }
    pub fn session_key(&self, channel: Digest, connection: Digest, direction: u8) -> Digest {
        self.tag(
            b"worth/1 WAL directional key",
            &channel,
            &[connection.as_slice(), &[direction]].concat(),
        )
    }
    fn authorize(&self, core: &Core, principal: PrincipalId) -> Result<(), Error> {
        core.require_open()?;
        if core.rel.principal_status(principal)? != crate::PrincipalStatus::Active {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        let view = core.open_view(MAIN, Reader::new(principal), None)?;
        if !view
            .view
            .permits(self.ability, self.target(core.config.engine.id()))?
        {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        Ok(())
    }
}

pub struct ReplicaSource<'a, P> {
    home: &'a Home<P>,
    site: ReplicaSite,
    binding: ReplicaBinding,
}
impl<P: WorthProgram> Home<P> {
    #[inline]
    pub fn replica_source(&self, site: ReplicaSite) -> Result<ReplicaSource<'_, P>, Error> {
        let binding = site.bind(self.core.config.engine.id(), &self.core.program)?;
        Ok(ReplicaSource {
            home: self,
            site,
            binding,
        })
    }
}
impl<P> ReplicaSource<'_, P> {
    pub fn released_rows(&self) -> u64 {
        self.home
            .core
            .released_rows
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn channel(&self) -> Digest {
        self.binding.channel
    }
    pub fn authorize(&self, principal: PrincipalId) -> Result<(), Error> {
        self.site.authorize(&self.home.core, principal)
    }
    /// Evidence for `point` itself on a packet completing its offer, else for a prefix.
    fn token(&self, point: ReplicaPoint, completes: bool) -> Digest {
        let label: &[u8] = if completes {
            b"replica resume"
        } else {
            b"replica resume prefix"
        };
        derive(
            Domain::Cursor,
            &[
                label,
                self.home.core.config.cursor_secret(),
                &self.binding.channel,
                &point.to_bytes(),
            ],
        )
    }
    /// The token must be this source's own for the resumed point or held
    /// prefix, so a peer cannot claim progress it was never offered.
    fn resume(&self, bytes: &[u8]) -> Result<Option<ReplicaResume>, Error> {
        if bytes.is_empty() {
            return Ok(None);
        }
        let resume = ReplicaResume::from_bytes(bytes)?;
        if self.token(resume.point, resume.is_whole()) != resume.token {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        Ok(Some(resume))
    }
}

struct Follower {
    rel: Replica,
    lowered: Lowered,
    site: ReplicaSite,
    channel: Digest,
}
pub struct ReadReplica<P> {
    inner: Arc<Follower>,
    program: PhantomData<fn() -> P>,
}
impl<P> Clone for ReadReplica<P> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            program: PhantomData,
        }
    }
}
impl<P> ReadReplica<P> {
    pub const MAX_TRANSFER: usize = ReplicaTransfer::MAX_BYTES + 64;
    pub(crate) fn open(
        source: StoreSource,
        config: worth_home::HomeConfig,
        home: HomeId,
        program: &ProgramDecl,
        lowered: Lowered,
        site: ReplicaSite,
    ) -> Result<Self, Error> {
        let binding = site.bind(home, program)?;
        let rel = Replica::open(
            source,
            lowered.schema.clone(),
            config,
            site.deployment,
            binding,
        )?;
        Ok(Self {
            inner: Arc::new(Follower {
                rel,
                lowered,
                site,
                channel: binding.channel,
            }),
            program: PhantomData,
        })
    }
    pub fn status(&self) -> Result<ReplicaStatus, Error> {
        Ok(self.inner.rel.status()?)
    }
    pub fn channel(&self) -> Digest {
        self.inner.channel
    }
    pub fn site(&self) -> &ReplicaSite {
        &self.inner.site
    }
    /// What the source resumes from: the parts held of an offer sent in
    /// parts, else the durable point, else nothing (a base is due).
    pub fn resume(&self) -> Result<Vec<u8>, Error> {
        let resume = self.inner.rel.resume()?;
        Ok(resume.map_or_else(Vec::new, |resume| resume.to_bytes()))
    }
    /// Receives one authenticated packet and returns the durable point:
    /// `None` until a base installs.
    pub fn receive(&self, packet: &[u8]) -> Result<Option<ReplicaPoint>, Error> {
        let (token, rest) = packet
            .split_first_chunk::<32>()
            .ok_or(worth_store::Error::ReplicaRole)?;
        let (tag, data) = rest
            .split_first_chunk::<32>()
            .ok_or(worth_store::Error::ReplicaRole)?;
        if packet.len() > Self::MAX_TRANSFER
            || *tag != self.site().import_tag(self.channel(), *token, data)
        {
            return Err(Error::from(worth_store::Error::ReplicaRole));
        }
        Ok(self.inner.rel.receive(data, *token)?)
    }
    pub fn apply(&self) -> Result<(), Error> {
        Ok(self.inner.rel.apply()?)
    }
    pub fn retired(&self) -> Result<(), Error> {
        Ok(self.inner.rel.retired()?)
    }
}
