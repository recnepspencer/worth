use super::TableId;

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

impl super::EntityDecl {
    /// Discloses every row exactly with the row of `owner` (in `table`)
    /// its field at `via` names.
    pub const fn disclosed_with(self, owner: &'static str, table: TableId, via: u16) -> Self {
        Self {
            disclosed: Some(DisclosedWith { owner, table, via }),
            ..self
        }
    }
    /// Owned by rows of `parent` (in `table`), keyed by the field at `key`
    /// if any.
    pub const fn owned_by(self, parent: &'static str, table: TableId, key: Option<u16>) -> Self {
        Self {
            owner: Some(OwnerDecl { parent, table, key }),
            ..self
        }
    }
}
