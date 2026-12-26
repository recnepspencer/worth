//! What the simulator knows without asking the home: the authored rows, who
//! owns them and who may read them.
use std::collections::BTreeMap;

pub const CONTAINERS: usize = 4;
pub const ROOTS: usize = 2;
pub const SCOPES: usize = 3;
pub const READERS: usize = 2;
pub const RECIPES: usize = 3;

/// Someone granted some of the owners' scopes.
#[derive(Clone, Debug)]
pub struct Reader {
    pub scopes: [bool; SCOPES],
    /// Whether every grant also shows costs.
    pub priced: bool,
}

impl Reader {
    pub fn all() -> [Self; READERS] {
        [(true, true), (false, false)].map(|(last, priced)| Self {
            scopes: [true, true, last],
            priced,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub container: usize,
    pub scope: usize,
    pub offset: i64,
    pub cost: i64,
    /// The container it places inside itself.
    pub inner: Option<usize>,
    pub recipe: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub scope: usize,
    pub weight: i64,
    pub steps: i64,
}

/// The authored rows of one line, by the label each was inserted under.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    pub members: BTreeMap<usize, Member>,
    pub recipes: BTreeMap<usize, Recipe>,
    pub next: usize,
}

impl Default for Assembly {
    fn default() -> Self {
        let recipe = |at| Recipe {
            scope: at % SCOPES,
            weight: 1,
            steps: 1,
        };
        Self {
            members: BTreeMap::new(),
            recipes: (0..RECIPES).map(|at| (at, recipe(at))).collect(),
            next: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Edit {
    Insert(Member),
    Offset(usize, i64),
    Cost(usize, i64),
    Move(usize, usize),
    Delete(usize),
    Nest(usize, Option<usize>),
    Supply(usize, Option<usize>),
    Weight(usize, i64),
    /// Changes the part of a recipe no one is released.
    Steps(usize, i64),
}

#[derive(Clone, Debug)]
pub enum Op {
    Edit {
        feature: bool,
        edit: Edit,
    },
    Grant {
        reader: usize,
        scope: usize,
        on: bool,
    },
    Fork,
    Merge,
    Reopen,
    Hold(usize),
}

impl Edit {
    pub fn moves(&self) -> bool {
        matches!(self, Self::Move(..))
    }
}

impl Assembly {
    /// Applies `edit`; false where its row is gone and there is nothing to do.
    pub fn apply(&mut self, edit: &Edit) -> bool {
        let member = |at: &usize| self.members.contains_key(at);
        match edit {
            Edit::Insert(new) => {
                self.members.insert(self.next, new.clone());
                self.next += 1;
                return true;
            }
            Edit::Weight(at, weight) => {
                return self.recipes.get_mut(at).is_some_and(|recipe| {
                    recipe.weight = *weight;
                    true
                });
            }
            Edit::Steps(at, steps) => {
                return self.recipes.get_mut(at).is_some_and(|recipe| {
                    recipe.steps = *steps;
                    true
                });
            }
            Edit::Offset(at, _)
            | Edit::Cost(at, _)
            | Edit::Move(at, _)
            | Edit::Delete(at)
            | Edit::Nest(at, _)
            | Edit::Supply(at, _)
                if !member(at) =>
            {
                return false;
            }
            _ => {}
        }
        match edit {
            Edit::Delete(at) => {
                self.members.remove(at);
            }
            Edit::Offset(at, offset) => self.member(*at).offset = *offset,
            Edit::Cost(at, cost) => self.member(*at).cost = *cost,
            Edit::Move(at, scope) => self.member(*at).scope = *scope,
            Edit::Nest(at, inner) => self.member(*at).inner = *inner,
            Edit::Supply(at, recipe) => self.member(*at).recipe = *recipe,
            Edit::Insert(_) | Edit::Weight(..) | Edit::Steps(..) => {}
        }
        true
    }

    fn member(&mut self, at: usize) -> &mut Member {
        self.members.get_mut(&at).expect("a live member")
    }

    /// Whether this line still has the row `edit` changes as `base` had it.
    pub fn agrees(&self, base: &Self, edit: &Edit) -> bool {
        match edit {
            Edit::Insert(_) => true,
            Edit::Weight(at, _) | Edit::Steps(at, _) => {
                self.recipes.get(at) == base.recipes.get(at)
            }
            Edit::Offset(at, _)
            | Edit::Cost(at, _)
            | Edit::Move(at, _)
            | Edit::Delete(at)
            | Edit::Nest(at, _)
            | Edit::Supply(at, _) => self.members.get(at) == base.members.get(at),
        }
    }

    /// Merges `line`, which left at `base`. No row changed on both.
    pub fn take(&mut self, base: &Self, line: Self) {
        for at in 0..self.next {
            if line.members.get(&at) != base.members.get(&at) {
                match line.members.get(&at) {
                    Some(member) => self.members.insert(at, member.clone()),
                    None => self.members.remove(&at),
                };
            }
        }
        for (at, recipe) in line.recipes {
            if base.recipes.get(&at) != Some(&recipe) {
                self.recipes.insert(at, recipe);
            }
        }
    }

    /// What `reader` may see of these rows, and how many recipes are
    /// stand-ins: known by a weight released to it, and different in all
    /// else. A cost it is not shown is another cost.
    pub fn seen_by(&self, reader: &Reader) -> (Self, usize) {
        let mut seen = self.clone();
        seen.members.retain(|_, member| reader.scopes[member.scope]);
        if !reader.priced {
            seen.members
                .values_mut()
                .for_each(|m| m.cost = 500 - m.cost);
        }
        let mut stand_ins = 0;
        let supplied: Vec<_> = seen.members.values().filter_map(|m| m.recipe).collect();
        seen.recipes.retain(|at, recipe| {
            if reader.scopes[recipe.scope] {
                return true;
            }
            recipe.steps = 7_000 - recipe.steps;
            let released = supplied.contains(at);
            stand_ins += usize::from(released);
            released
        });
        (seen, stand_ins)
    }
}
