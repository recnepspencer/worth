//! The one node store a paged BM25 corpus keeps all four of its trees in:
//! a paged tree store per tree, sharing the home's pages, each with its
//! own decoded-node cache.

use std::sync::Arc;

use worth_authz::{CorpusEntry, CorpusRoots, CorpusStats, DocumentKey, PostingKey};
use worth_id::{EntityId, ScopeKey};
use worth_ptree::{Count, Node, NodeId, NodeStore};
use worth_store::PageRef;

use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, Persisted};
use crate::Error;

/// A corpus's trees, each in its own paged tree store over one home's pages.
#[derive(Clone)]
pub(crate) struct CorpusPages {
    documents: PagedTreeStore<DocumentKey, CorpusEntry, CorpusStats>,
    postings: PagedTreeStore<PostingKey, u32, Count>,
    located: PagedTreeStore<EntityId, ScopeKey, Count>,
    scopes: PagedTreeStore<ScopeKey, u64, Count>,
}

impl CorpusPages {
    pub(crate) fn over(pages: &Pages) -> Self {
        Self {
            documents: PagedTreeStore::over(pages),
            postings: PagedTreeStore::over(pages),
            located: PagedTreeStore::over(pages),
            scopes: PagedTreeStore::over(pages),
        }
    }
}

/// A flushed corpus's root pages, in documents, postings, located and
/// scopes order.
pub(super) type CorpusRootPages = [Option<PageRef>; 4];

pub(super) fn inspect_roots(pages: &Pages, roots: CorpusRootPages) -> Result<(), Error> {
    let [documents, postings, located, scopes] = roots;
    pages.inspect_root::<DocumentKey, CorpusEntry, CorpusStats>(documents)?;
    pages.inspect_root::<PostingKey, u32, Count>(postings)?;
    pages.inspect_root::<EntityId, ScopeKey, Count>(located)?;
    pages.inspect_root::<ScopeKey, u64, Count>(scopes)
}

pub(super) fn root_pages(roots: &CorpusRoots<CorpusPages>) -> CorpusRootPages {
    [
        roots.documents().copied(),
        roots.postings().copied(),
        roots.located().copied(),
        roots.scopes().copied(),
    ]
}

pub(super) fn corpus_roots(pages: CorpusRootPages) -> CorpusRoots<CorpusPages> {
    let [documents, postings, located, scopes] = pages;
    CorpusRoots::new(documents, postings, located, scopes)
}

macro_rules! delegate {
    ($field:ident: $k:ty, $v:ty, $s:ty) => {
        impl NodeStore<$k, $v, $s> for CorpusPages {
            type Handle = PageRef;
            type Error = Error;

            fn load(&self, handle: &PageRef) -> Result<Arc<Node<$k, $v, $s, PageRef>>, Error> {
                self.$field.load(handle)
            }

            fn persist(&self, node: &Node<$k, $v, $s, PageRef>) -> Result<PageRef, Error> {
                self.$field.persist(node)
            }

            fn once(&self, id: NodeId, evict: bool, walk: impl FnOnce() -> Persisted) -> Persisted {
                self.$field.once(id, evict, walk)
            }
        }
    };
}

delegate!(documents: DocumentKey, CorpusEntry, CorpusStats);
delegate!(postings: PostingKey, u32, Count);
delegate!(located: EntityId, ScopeKey, Count);
delegate!(scopes: ScopeKey, u64, Count);

impl PageCodec for CorpusEntry {
    type Wire = Vec<(String, u32)>;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok(self.terms().to_vec())
    }

    fn unwire(terms: Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::from_terms(terms))
    }
}

impl PageCodec for CorpusStats {
    type Wire = (u64, u64);

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.documents(), self.total_length()))
    }

    fn unwire((documents, total): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::new(documents, total))
    }
}

/// A corpus refusal as this crate's: a page that failed while the corpus
/// read it is the store's own error.
pub(crate) fn corpus_error(error: worth_authz::Error<Error>) -> Error {
    use worth_authz::Error as A;
    Error::Authz(match error {
        A::CorpusStore(store) => return store,
        A::TraversalBudgetExceeded { budget } => A::TraversalBudgetExceeded { budget },
        A::UnknownEdge { from, to } => A::UnknownEdge { from, to },
        A::EdgeOverflow { from, to } => A::EdgeOverflow { from, to },
        A::AudienceMismatch { selected, head } => A::AudienceMismatch { selected, head },
        A::FieldCountMismatch { expected, found } => A::FieldCountMismatch { expected, found },
        A::UnsealedSecretField { field } => A::UnsealedSecretField { field },
        A::SecretOutsideSecretField { field } => A::SecretOutsideSecretField { field },
        A::SecretFieldNotIndexable => A::SecretFieldNotIndexable,
        A::FilterNotBoolean => A::FilterNotBoolean,
        A::FilterOperandUnbound { operand } => A::FilterOperandUnbound { operand },
        A::FilterOperandKind { operand, kind } => A::FilterOperandKind { operand, kind },
        A::Expression(inner) => A::Expression(inner),
        A::NotSummable { field, kind } => A::NotSummable { field, kind },
        A::AggregateOverflow { field } => A::AggregateOverflow { field },
        A::CursorOrderMismatch => A::CursorOrderMismatch,
        A::ZeroLimit => A::ZeroLimit,
        A::PrincipalInactive { principal } => A::PrincipalInactive { principal },
        A::MissingRight {
            principal,
            ability,
            target,
        } => A::MissingRight {
            principal,
            ability,
            target,
        },
        A::RowsOutOfReach {
            ability,
            branch,
            unreachable,
        } => A::RowsOutOfReach {
            ability,
            branch,
            unreachable,
        },
        A::DirectWriteForbidden { branch } => A::DirectWriteForbidden { branch },
        A::ApproverRequired { branch } => A::ApproverRequired { branch },
        A::ActorNotDistinct { principal } => A::ActorNotDistinct { principal },
        A::RecordedActorMissing { acting } => A::RecordedActorMissing { acting },
        A::DelegationBroken {
            grant,
            parent,
            fault,
        } => A::DelegationBroken {
            grant,
            parent,
            fault,
        },
        A::GrantWithdrawn { grant, target } => A::GrantWithdrawn { grant, target },
        A::FreshAuthRefused { refusal } => A::FreshAuthRefused { refusal },
        A::DeleteForbidden { branch } => A::DeleteForbidden { branch },
        A::MergeAsSourceForbidden { branch } => A::MergeAsSourceForbidden { branch },
        A::MergeIntoForbidden { branch } => A::MergeIntoForbidden { branch },
        A::BranchFromForbidden { branch } => A::BranchFromForbidden { branch },
        A::QuorumUnmet { branch, rule } => A::QuorumUnmet { branch, rule },
        A::AuthorsUnknown { branch } => A::AuthorsUnknown { branch },
        A::ApproverRepeated { approver } => A::ApproverRepeated { approver },
    })
}
