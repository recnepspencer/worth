//! Entities: rows with generational identity, their uniqueness, exclusive
//! aspect groups and ownership.

use worth_id::TableId;
use worth_value::SchemaDescriptor;

use super::index::IndexDecl;
use crate::row::{lower, FieldDecl, FieldId, WorthRow};
use crate::Error;

/// Where a row lives, which decides whether it forks and rewinds.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RowScope {
    /// Authored state: forks with branches and rewinds on undo.
    Branch,
    /// Home-wide records: never fork or rewind with a branch. Observed,
    /// never persisted state is a [`WorthObservedChannel`](crate::observed::WorthObservedChannel).
    Home,
}

/// A uniqueness constraint over field positions.
///
/// By default values are unique within one disclosure scope, so a
/// conflict never reveals a row the writer cannot see (`(scope_key, key)`).
/// Global uniqueness is an explicit opt-in that carries an existence signal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UniqueDecl {
    pub(crate) fields: &'static [u16],
    global: bool,
}

impl UniqueDecl {
    /// Unique within each disclosure scope.
    pub const fn scoped(fields: &'static [u16]) -> Self {
        Self {
            fields,
            global: false,
        }
    }

    /// Unique across every scope; a refused write tells the writer that a
    /// row it may not see holds the value.
    pub const fn global(fields: &'static [u16]) -> Self {
        Self {
            fields,
            global: true,
        }
    }

    pub fn fields(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.fields.iter().map(|&index| usize::from(index))
    }

    pub const fn is_global(&self) -> bool {
        self.global
    }
}

/// A group of aspects of which a row holds at most one at a time; switching
/// variants on two branches surfaces as a structural merge conflict.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OneOfDecl {
    group: &'static str,
    aspects: &'static [&'static str],
}

impl OneOfDecl {
    pub const fn new(group: &'static str, aspects: &'static [&'static str]) -> Self {
        Self { group, aspects }
    }

    pub const fn group(&self) -> &'static str {
        self.group
    }

    pub const fn aspects(&self) -> &'static [&'static str] {
        self.aspects
    }
}

/// An owned child: deleting the parent deletes its children, and children
/// are keyed by `(parent, key)` when a key field is declared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnerDecl {
    parent: &'static str,
    table: TableId,
    key: Option<u16>,
}

impl OwnerDecl {
    pub const fn parent(&self) -> &'static str {
        self.parent
    }

    /// The table of the owning entity's rows.
    pub const fn table(&self) -> TableId {
        self.table
    }

    pub fn key(&self) -> Option<usize> {
        self.key.map(usize::from)
    }
}

/// How an entity is disclosed exactly with its owner's rows: each row
/// points at one row of `owner` through its required field `via`, which
/// never changes, sits in that row's scope, takes no grant or deny of its
/// own, and is seen by exactly the audiences that see its owner. A tier-one
/// output may then read its row's owner and the owner's other such rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisclosedWith {
    owner: &'static str,
    table: TableId,
    via: u16,
}

impl DisclosedWith {
    /// The owner entity's persisted name.
    pub const fn owner(&self) -> &'static str {
        self.owner
    }

    /// The table of the owner's rows.
    pub const fn table(&self) -> TableId {
        self.table
    }

    /// The position of the field naming the owner row.
    pub fn via(&self) -> usize {
        usize::from(self.via)
    }
}

/// Compare the encoded value, never the address of the derive's encoder.
#[derive(Clone, Copy, Debug)]
struct FrozenWhen {
    field: u16,
    encode: fn() -> Result<worth_value::Value, Error>,
}

impl PartialEq for FrozenWhen {
    fn eq(&self, other: &Self) -> bool {
        self.field == other.field && (self.encode)() == (other.encode)()
    }
}
impl Eq for FrozenWhen {}

/// The declaration of one entity table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntityDecl {
    name: &'static str,
    table: TableId,
    version: u16,
    scope: RowScope,
    fields: &'static [FieldDecl],
    unique: &'static [UniqueDecl],
    one_of: &'static [OneOfDecl],
    owner: Option<OwnerDecl>,
    indexes: &'static [IndexDecl],
    inline_relations: &'static [crate::decl::RelationDecl],
    topological_ranks: &'static [crate::decl::TopologicalRank],
    deadline: Option<(u16, &'static str)>,
    structural: bool,
    witnessed: bool,
    answers: Option<&'static str>,
    awaited: bool,
    part_of: Option<&'static str>,
    isolated: bool,
    disclosed: Option<DisclosedWith>,
    freeze: Option<FrozenWhen>,
    principal: bool,
    key: Option<(crate::decl::KeyDecl, bool)>,
    pub(crate) lineage: Option<(&'static crate::naming::NamingSchemeDecl, bool)>,
}

impl EntityDecl {
    #[doc(hidden)]
    pub const fn __derived_profile<P: crate::field::Profile>(self) -> Self {
        Self {
            structural: P::STRUCTURAL,
            ..self
        }
    }

    pub const fn is_structural(&self) -> bool {
        self.structural
    }

    /// Admits `source` as a boolean over this entity's fields, for the
    /// declaration `item`.
    pub(crate) fn admit_expression(
        &self,
        item: &str,
        source: &str,
    ) -> Result<crate::filter::ExpressionFilter, Error> {
        super::expression::admit_over(
            self.field_decls(),
            source,
            worth_expr::ExpressionProfile::interactive(),
        )
        .map_err(|reason| Error::invalid(item, reason))
    }

    /// An entity named `name` whose rows live in `table`, which program
    /// assembly checks is [`TableId::derive`] of the name.
    pub const fn new(name: &'static str, table: TableId, version: u16, scope: RowScope) -> Self {
        Self {
            name,
            table,
            version,
            scope,
            fields: &[],
            unique: &[],
            one_of: &[],
            owner: None,
            indexes: &[],
            inline_relations: &[],
            topological_ranks: &[],
            deadline: None,
            structural: false,
            witnessed: false,
            answers: None,
            awaited: false,
            part_of: None,
            isolated: false,
            disclosed: None,
            freeze: None,
            principal: false,
            key: None,
            lineage: None,
        }
    }

    /// The exclusive validity boundary and its ordered index.
    pub const fn valid_until(mut self, field: u16, index: &'static str) -> Self {
        self.deadline = Some((field, index));
        self
    }

    pub const fn deadline(&self) -> Option<(u16, &'static str)> {
        self.deadline
    }

    #[doc(hidden)]
    pub const fn lineage(
        mut self,
        scheme: &'static crate::naming::NamingSchemeDecl,
        native: bool,
    ) -> Self {
        self.lineage = Some((scheme, native));
        self
    }

    pub const fn emitted(mut self, key: crate::decl::KeyDecl, owner_wide: bool) -> Self {
        self.key = Some((key, owner_wide));
        self
    }
    pub const fn emission_key(&self) -> Option<(crate::decl::KeyDecl, bool)> {
        self.key
    }

    #[doc(hidden)]
    pub const fn __answers<Q: crate::decl::WorthProducer, S: WorthEntity>(mut self) -> Self {
        let question = Q::PRODUCER;
        assert!(
            !question.requires_fresh_occurrence(),
            "answers require a reusable fresh producer"
        );
        assert!(
            matches!(S::ENTITY.scope(), RowScope::Branch),
            "answer subjects live on a branch"
        );
        assert!(
            question.reads_row(S::ROW_NAME),
            "the question must declare its subject in reads(...)"
        );
        self.answers = Some(question.name());
        self.witnessed()
    }

    /// The producer whose evidence this witnessed entity stores.
    pub const fn answers(&self) -> Option<&'static str> {
        self.answers
    }

    #[doc(hidden)]
    pub const fn __awaited(mut self) -> Self {
        self.awaited = true;
        self
    }

    /// Whether a person or a job supplies this answer's value after the
    /// ask, so the home must hold a check for it.
    pub const fn awaits_answer(&self) -> bool {
        self.awaited
    }

    /// Each row is one part of a row of answer `A`, and carries the same
    /// witnesses.
    #[doc(hidden)]
    pub const fn __part_of<A: WorthEntity>(mut self) -> Self {
        self.part_of = Some(A::ROW_NAME);
        self.witnessed()
    }

    /// The answer whose value comes with rows of this entity, if it is one
    /// of an answer's parts.
    pub const fn part_of(&self) -> Option<&'static str> {
        self.part_of
    }

    /// Each authored row is disclosed through all of its witnesses.
    pub const fn witnessed(mut self) -> Self {
        self.witnessed = true;
        self
    }

    pub const fn is_witnessed(&self) -> bool {
        self.witnessed
    }
}

/// Uninhabited key marker for entities that do not declare `keyed = MyKey`.
/// Does not implement [`WorthKey`](crate::key::WorthKey), so keyed lookup and
/// keyed insertion fail at compile time on unkeyed entities.
pub enum NoKey {}

/// An entity table: rows with generational [`worth_id::EntityId`]s.
// v2-guard: law-trait
pub trait WorthEntity: WorthRow<Kind = ()> {
    const EDITS: &'static [crate::decl::ActionDecl] = &[];
    /// Fixed disclosure scope and optional key derived from authored fields.
    fn placement_scope() -> Option<worth_id::ScopeKey> {
        None
    }
    fn placement_key(&self) -> Result<Option<worth_value::RawBytes>, crate::Error> {
        Ok(None)
    }
    type Origin;
    type Profile: crate::field::Profile;
    /// Declared typed key for keyed insertion and [`EntityRef::keyed`](crate::EntityRef::keyed).
    type Key;
    /// The declaration; its table derives from the persisted name, so it is
    /// stable across Rust renames.
    const ENTITY: EntityDecl;

    /// The row as one reader observes it: open fields as their values,
    /// fields the reader may be refused as [`crate::row::Disclosed`] or
    /// [`crate::row::Sealed`].
    type View;

    /// The view of one row's disclosed slots, one per declared field.
    fn view(slots: &[Option<worth_authz::DisclosedField>]) -> Result<Self::View, crate::Error>;

    /// [`Openness<true>`] when no field is sensitive, gated by a capability
    /// or secret, so the row is [`AllOpen`].
    type Openness;
}

/// Whether every field of an entity is open, as the type the derive names.
// v2-guard: plain-data
pub struct Openness<const ALL_OPEN: bool>;

/// An entity whose every field is open: a reader who may see the row sees
/// all of it, so it may be read whole. An entity with a sensitive,
/// capability or secret field is read as its [`WorthEntity::View`], which
/// says per field what the reader may see.
// v2-guard: law-trait
pub trait AllOpen: WorthEntity<Openness = Openness<true>> {}

impl<E: WorthEntity<Openness = Openness<true>>> AllOpen for E {}

/// The entity whose rows are the program's principals, declared
/// `#[worth(name = "...", principal)]`: a principal the home registers is
/// minted in its table, and placed on a branch under that same id.
// v2-guard: law-trait
pub trait WorthPrincipal: WorthEntity {}

/// An entity owned by rows of [`WorthOwned::Parent`].
// v2-guard: law-trait
pub trait WorthOwned: WorthEntity {
    type Parent: WorthEntity;
}

mod properties;

/// An insert accepts an authored row or its generated input. The host supplies
/// the authenticated principal after decoding the action on each attempt.
// v2-guard: law-trait
pub trait InsertRow {
    type Entity: WorthEntity;
    fn into_row(self, actor: worth_id::EntityId) -> Result<Self::Entity, crate::Error>;
}
impl<E: WorthEntity> InsertRow for E {
    type Entity = E;
    fn into_row(self, _: worth_id::EntityId) -> Result<E, crate::Error> {
        Ok(self)
    }
}
