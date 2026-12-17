//! The rig a test edits: its frames, its members and the session that
//! commits each edit.
use super::*;
use crate::suite::fixture::{principal, OWNER};
use worth_query_host::{Acted, Committed, Error, Run, Session};

/// An edit of one member, or the member's removal.
pub(super) enum Edit<'a> {
    Plan(&'a str),
    Pegs(&'a str),
    Host(Option<EntityRef<Peg>>),
    After(usize),
    Bias(u64),
    Delete,
}

pub(super) struct Rig {
    pub(super) shared: Shared,
    pub(super) home: Home<Rigging>,
    pub(super) s: Session<Rigging>,
    pub(super) frames: Vec<EntityRef<Frame>>,
    pub(super) members: Vec<EntityRef<Member>>,
}

impl Rig {
    /// One frame with a member at each position, laying out `plans` and
    /// raising `pegs`; each stud's mark lists the tags `marks` gives it.
    pub(super) fn new(plans: &[&str], pegs: &[&str], marks: &[(&str, &str)]) -> Self {
        Self::framed(&vec![0; plans.len()], plans, pegs, marks)
    }

    /// [`Rig::new`], each member in the frame `frames` gives it, at the next
    /// position there.
    pub(super) fn framed(
        frames: &[usize],
        plans: &[&str],
        pegs: &[&str],
        marks: &[(&str, &str)],
    ) -> Self {
        let shared = Shared::default();
        shared.mark(marks);
        let home = open(&shared);
        let who = principal(&home, "rigger", OWNER);
        let s = home.session(who).unwrap();
        let ((frames, members), _) = s
            .act::<Build, _>(Run::Fresh, who, None, |d| {
                let count = frames.iter().max().map_or(0, |last| last + 1);
                let mut built = Vec::new();
                for _ in 0..count {
                    built.push(d.insert(Frame { revision: 0 })?);
                }
                let (mut members, mut next) = (Vec::new(), vec![0; count]);
                for (&at, (plan, pegs)) in frames.iter().zip(plans.iter().zip(pegs)) {
                    members.push(d.insert(Member {
                        frame: built[at],
                        position: next[at],
                        plan: text(plan),
                        pegs: text(pegs),
                        host: None,
                        after: None,
                        bias: 0,
                    })?);
                    next[at] += 1;
                }
                Ok((built, members))
            })
            .and_then(Acted::executed)
            .unwrap();
        Self {
            shared,
            home,
            s,
            frames,
            members,
        }
    }

    /// Braces `from` on `to` in one commit.
    pub(super) fn brace(&self, from: EntityRef<Peg>, to: EntityRef<Peg>) {
        self.s
            .act::<Build, _>(Run::Fresh, self.s.principal(), None, |d| {
                d.relate::<Brace>(from, to)
            })
            .and_then(Acted::executed)
            .unwrap();
    }

    /// Apply `edits` in one commit.
    pub(super) fn edit(&self, edits: &[(usize, Edit<'_>)]) -> Result<Committed, Error> {
        self.s
            .act::<Build, _>(Run::Fresh, self.s.principal(), None, |d| {
                for (at, edit) in edits {
                    let id = self.members[*at];
                    match edit {
                        Edit::Plan(plan) => d.set(id, Member::PLAN, text(plan))?,
                        Edit::Pegs(pegs) => d.set(id, Member::PEGS, text(pegs))?,
                        Edit::Host(host) => d.set(id, Member::HOST, *host)?,
                        Edit::After(at) => d.set(id, Member::AFTER, Some(self.members[*at]))?,
                        Edit::Bias(bias) => d.set(id, Member::BIAS, *bias)?,
                        Edit::Delete => d.delete(id)?,
                    }
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .map(|(_, receipt)| receipt)
    }

    /// The live row of `query` whose key `key_of` reads as `key`.
    pub(super) fn row<Q>(
        &self,
        query: Q,
        key: &str,
        key_of: fn(Q::From) -> String,
    ) -> EntityRef<Q::From>
    where
        Q: WorthQuery,
        Q::From: AllOpen,
        Rigging: Declares<Query, Q> + Declares<Entity, Q::From>,
    {
        let pin = self.s.pin().unwrap();
        let page = pin.query(query).unwrap();
        let mut ids = page.rows().iter().map(|r| r.id().unwrap());
        ids.find(|&id| key_of(pin.row(id).unwrap()) == key).unwrap()
    }

    pub(super) fn peg(&self, key: &str) -> EntityRef<Peg> {
        self.row(Pegs, key, |peg| peg.key.as_str().to_owned())
    }

    pub(super) fn stud(&self, key: &str) -> EntityRef<Stud> {
        self.row(Studs, key, |stud| stud.key.as_str().to_owned())
    }

    pub(super) fn tag(&self, key: &str) -> EntityRef<Tag> {
        self.row(Tags, key, |tag| tag.key.as_str().to_owned())
    }

    pub(super) fn name_of<E: WorthEntity>(&self, row: EntityRef<E>) -> EntityName {
        self.s.pin().unwrap().name_of(row.id()).unwrap().unwrap()
    }

    pub(super) fn resolve(
        &self,
        name: EntityName,
        selection: NameSelection,
    ) -> ResolvedName<EntityId> {
        self.s.pin().unwrap().resolve_name(name, selection).unwrap()
    }

    /// The names `name` splits into, sorted.
    pub(super) fn descendants(&self, name: EntityName) -> Vec<EntityId> {
        let found = self.resolve(name, NameSelection::AllDescendants);
        let ResolvedName::Plural(mut found) = found else {
            panic!("the split leads to both successors");
        };
        found.sort();
        found
    }

    pub(super) fn output(&self, at: usize) -> u64 {
        let pin = self.s.pin().unwrap();
        pin.produced::<Layout, _>(self.members[at])
            .unwrap()
            .unwrap()
    }
}
