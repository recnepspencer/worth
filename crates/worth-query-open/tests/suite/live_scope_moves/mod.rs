//! A row moved between two scopes its reader sees changes nothing the
//! reader observes, so every page, cursor, fold, group and change stream
//! stays what a fresh read discloses; and a move the reader cannot see
//! changes nothing at all. Every order is checked against [`Kind::listing`],
//! which sorts by sort key and then entity without the engine's help.

mod histories;
mod pages;
mod paging;
mod views;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, RebacPolicy, Rights,
    ScopeKey, WorthBinaryValue, WorthEntity, WorthIndex, WorthQuery,
};
use worth_query_host::{
    Cursor, DisclosedEntity, Draft, Error, Grant, GrantTarget, Home, QueryPage, Session,
    SnapshotRead,
};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, grant, principal, OWNER, SCOPE, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "moves.item")]
pub struct Item {
    pub code: i64,
    pub rank: i64,
    #[worth(sensitive)]
    pub risk: i64,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "moves.op")]
#[repr(u8)]
pub enum MoveOp {
    Insert {
        scope: ScopeKey,
        code: i64,
        rank: i64,
        risk: i64,
    } = 1,
    InsertTied {
        scope: ScopeKey,
        count: u32,
    } = 2,
    SetCode {
        row: EntityRef<Item>,
        code: i64,
    } = 3,
    SetRank {
        row: EntityRef<Item>,
        rank: i64,
    } = 4,
    SetRisk {
        row: EntityRef<Item>,
        risk: i64,
    } = 5,
    MoveScope {
        row: EntityRef<Item>,
        scope: ScopeKey,
    } = 6,
    Delete {
        row: EntityRef<Item>,
    } = 7,
}

#[worth_query_host::action(name = "moves.edit", writes(Item))]
pub fn edit_moves(
    w: &mut Draft<'_, Moves, EditMoves>,
    ops: worth_query_decl::BoundedVec<MoveOp, 4096>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Item>, 65536>, Error> {
    let mut created = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            MoveOp::Insert {
                scope,
                code,
                rank,
                risk,
            } => {
                created.push(w.in_scope(scope).insert(item(code, rank, risk))?);
            }
            MoveOp::InsertTied { scope, count } => {
                w.in_scope(scope);
                for _ in 0..count {
                    created.push(w.insert(item(1, 5, 0))?);
                }
            }
            MoveOp::SetCode { row, code } => w.set(row, Item::CODE, code)?,
            MoveOp::SetRank { row, rank } => w.set(row, Item::RANK, rank)?,
            MoveOp::SetRisk { row, risk } => w.set(row, Item::RISK, risk)?,
            MoveOp::MoveScope { row, scope } => w.move_scope(row, scope)?,
            MoveOp::Delete { row } => w.delete(row)?,
        }
    }
    Ok(worth_query_decl::BoundedVec::new(created)?)
}

#[derive(WorthIndex)]
#[worth(name = "moves.codes", on = Item, ordered(code))]
pub struct Codes;

/// Every row of one code through the ordered index, by entity alone.
#[derive(WorthQuery)]
#[worth(name = "moves.of_code", from = Item, public, select(code, rank, risk))]
pub struct OfCode {
    pub code: i64,
}

/// The first three of one code through the ordered index.
#[derive(WorthQuery)]
#[worth(name = "moves.first_of_code", from = Item, public, order_by(rank),
        select(code, rank, risk), limit = 3)]
pub struct FirstOfCode {
    pub code: i64,
}

#[derive(WorthQuery)]
#[worth(name = "moves.lowest", from = Item, public, order_by(rank),
        select(code, rank, risk), limit = 3)]
pub struct Lowest;

#[derive(WorthQuery)]
#[worth(name = "moves.highest", from = Item, public, order_by(rank = desc),
        select(code, rank, risk), limit = 3)]
pub struct Highest;

/// Ordered by a field only some scopes disclose, so withheld keys tie too.
#[derive(WorthQuery)]
#[worth(name = "moves.riskiest", from = Item, public, order_by(risk),
        select(code, rank, risk), limit = 3)]
pub struct ByRisk;

worth_program! {
    pub struct Moves;
    name: "moves.core",
    version: 1,



    declare: [Codes, Item, EditMoves, OfCode, FirstOfCode, Lowest, Highest, ByRisk],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Scopes the reader reads alike; the last shares `SCOPE`'s cluster, so a
/// move there rewrites only the directory.
pub const SEEN: [ScopeKey; 3] = [
    SCOPE,
    ScopeKey::__from_raw_storage(1),
    ScopeKey::__from_raw_storage(u64::MAX - 64),
];
/// The reader also reads sensitive fields here.
pub const CLEARED: ScopeKey = ScopeKey::__from_raw_storage(2);
/// No grant names this scope for the reader.
pub const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(7);
/// The reader is granted this scope and denied it.
pub const DENIED: ScopeKey = ScopeKey::__from_raw_storage(8);
/// How many rows one page of every limited query holds.
pub const LIMIT: usize = 3;
pub const CODES: i64 = 3;

pub struct World {
    pub home: Home<Moves>,
    pub editor: Session<Moves>,
    pub reader: Session<Moves>,
}

pub fn world() -> World {
    let home =
        worth_query_open::HomeBuilder::<Moves>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = principal(&home, "editor", OWNER);
    let reader = principal(&home, "reader", VIEWER);
    for scope in [SEEN[1], SEEN[2], CLEARED, HIDDEN, DENIED] {
        let at = GrantTarget::Scope(scope);
        grant(&home, (&format!("edit{scope:?}"), editor), OWNER, at);
        if scope != HIDDEN {
            grant(&home, (&format!("read{scope:?}"), reader), VIEWER, at);
        }
    }
    let cleared = &[Ability::ReadSensitive];
    let at = GrantTarget::Scope(CLEARED);
    grant(&home, ("cleared", reader), cleared, at);
    let deny = Grant::deny(
        worth_query_host::grant_named(b"denied"),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(DENIED),
    );
    home.govern(|tx| tx.grant(&deny)).unwrap();
    World {
        editor: home.session(editor).unwrap(),
        reader: home.session(reader).unwrap(),
        home,
    }
}

impl World {
    pub fn run(&self, ops: Vec<MoveOp>) -> Result<Vec<EntityRef<Item>>, Error> {
        self.editor
            .act(EditMoves {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            })
            .map(|ids| ids.to_vec())
            .map_err(worth_query_host::Error::from)
    }

    /// `count` rows of code 1 in `scope`, alike in every field.
    pub fn tied(&self, count: usize, scope: ScopeKey) -> Vec<EntityRef<Item>> {
        let mut rows = self
            .run(vec![MoveOp::InsertTied {
                scope,
                count: count as u32,
            }])
            .unwrap_or_else(|refused| panic!("inserts tied rows: {refused}"));
        rows.sort_by_key(|row| row.id());
        rows
    }

    pub fn place(&self, row: EntityRef<Item>, scope: ScopeKey) {
        self.run(vec![MoveOp::MoveScope { row, scope }]).unwrap();
    }
}

pub fn item(code: i64, rank: i64, risk: i64) -> Item {
    Item { code, rank, risk }
}

/// One row as its reader observes it; `None` where a field is withheld.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Shown {
    pub entity: EntityId,
    pub code: Option<i64>,
    pub rank: Option<i64>,
    pub risk: Option<i64>,
}

pub fn shown(rows: &[DisclosedEntity<Item>]) -> Vec<Shown> {
    (rows.iter())
        .map(|row| Shown {
            entity: row.entity(),
            code: row.value(Item::CODE).unwrap().present(),
            rank: row.value(Item::RANK).unwrap().present(),
            risk: row.value(Item::RISK).unwrap().present(),
        })
        .collect()
}

/// Every row `session` reads now, in entity order.
pub fn visible(session: &Session<Moves>) -> Vec<Shown> {
    let pin = session.pin().unwrap();
    let mut rows: Vec<Shown> = (0..CODES)
        .flat_map(|code| shown(pin.query(OfCode { code }).unwrap().rows()))
        .collect();
    rows.sort_by_key(|row| row.entity);
    rows
}

/// What one declared query orders and admits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    OfCode(i64),
    FirstOfCode(i64),
    Lowest,
    Highest,
    ByRisk,
}

impl Kind {
    pub fn limit(self) -> usize {
        match self {
            Self::OfCode(_) => usize::MAX,
            Self::FirstOfCode(_) | Self::Lowest | Self::Highest | Self::ByRisk => LIMIT,
        }
    }

    /// The whole listing of `rows`: by this query's key, then by entity.
    pub fn listing(self, rows: &[Shown]) -> Vec<Shown> {
        let mut rows = rows.to_vec();
        if let Self::OfCode(code) | Self::FirstOfCode(code) = self {
            rows.retain(|row| row.code == Some(code));
        }
        rows.sort_by_key(|row| self.position(row));
        rows
    }

    /// A row's place: withheld keys last, then the key, then the entity.
    pub fn position(self, row: &Shown) -> (bool, i64, EntityId) {
        let key = match self {
            Self::OfCode(_) => Some(0),
            Self::FirstOfCode(_) | Self::Lowest => row.rank,
            Self::Highest => row.rank.map(|rank| -rank),
            Self::ByRisk => row.risk,
        };
        (key.is_none(), key.unwrap_or(0), row.entity)
    }

    /// The page after `cursor`, or the first, as `session` reads it now.
    pub fn after(
        self,
        session: &Session<Moves>,
        cursor: Option<&Cursor>,
    ) -> Result<QueryPage<Item>, Error> {
        let pin = session.pin()?;
        macro_rules! page {
            ($query:expr) => {
                match cursor {
                    Some(cursor) => {
                        pin.query_with($query, worth_query_host::QueryOptions::After(cursor))
                    }
                    None => pin.query($query),
                }
            };
        }
        match self {
            Self::OfCode(code) => page!(OfCode { code }),
            Self::FirstOfCode(code) => page!(FirstOfCode { code }),
            Self::Lowest => page!(Lowest),
            Self::Highest => page!(Highest),
            Self::ByRisk => page!(ByRisk),
        }
    }

    pub fn read(self, session: &Session<Moves>) -> Vec<Shown> {
        shown(self.after(session, None).unwrap().rows())
    }

    /// The first page a fresh read of `session` must disclose.
    pub fn expected(self, session: &Session<Moves>) -> Vec<Shown> {
        let mut rows = self.listing(&visible(session));
        rows.truncate(self.limit());
        rows
    }
}
