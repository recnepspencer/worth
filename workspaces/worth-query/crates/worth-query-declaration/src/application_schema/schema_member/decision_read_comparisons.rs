//! Test-only comparison observation for declaration membership courts.
use super::ApplicationOperationDecisionReadTarget as ReadTarget;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(in crate::application_schema) enum Owner {
    Local,
    Global,
    Contribution,
}
#[derive(Clone, Copy, Default)]
pub(in crate::application_schema) struct Counts {
    pub local: u64,
    pub global: u64,
    pub contribution: u64,
}
#[derive(Clone, Copy, Default)]
struct State {
    active: Option<Owner>,
    recording: bool,
    counts: Counts,
}
thread_local! {
    static STATE: Cell<State> = Cell::new(State::default());
}
pub(in crate::application_schema) struct Scope(Option<Owner>);
impl Drop for Scope {
    fn drop(&mut self) {
        STATE.with(|state| {
            state.update(|mut value| {
                value.active = self.0;
                value
            })
        });
    }
}
pub(in crate::application_schema) fn enter(owner: Owner) -> Scope {
    STATE.with(|state| {
        let mut value = state.get();
        let previous = value.active;
        value.active = Some(owner);
        state.set(value);
        Scope(previous)
    })
}
pub(in crate::application_schema) fn comparison() {
    STATE.with(|state| {
        state.update(|mut value| {
            if value.recording {
                match value.active {
                    Some(Owner::Local) => value.counts.local += 1,
                    Some(Owner::Global) => value.counts.global += 1,
                    Some(Owner::Contribution) => value.counts.contribution += 1,
                    None => {}
                }
            }
            value
        })
    });
}
pub(in crate::application_schema) struct Workload(State);
impl Workload {
    pub fn start() -> Self {
        STATE.with(|state| {
            Self(state.replace(State {
                recording: true,
                ..State::default()
            }))
        })
    }
    pub fn snapshot(&self) -> Counts {
        STATE.with(|state| state.get().counts)
    }
}
impl Drop for Workload {
    fn drop(&mut self) {
        STATE.with(|state| state.set(self.0));
    }
}

// The borrowed view follows the declaration enum’s variant and field order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum ReadView<'a> {
    ManagedIndex(&'a crate::application_query::ApplicationQueryBindingReference),
    SharedOwnerManagedIndex(
        &'a crate::application_query::ApplicationQueryBindingReference,
        &'a str,
        &'a str,
        &'a str,
    ),
    Entity(&'a str),
    Field(&'a str, &'a str, &'a str),
    Relation(&'a str, &'a str, &'a str),
    RelationField(&'a str, &'a str, &'a str, &'a str, &'a str),
}
fn view(target: &ReadTarget) -> ReadView<'_> {
    match target {
        ReadTarget::ManagedIndex { parent } => ReadView::ManagedIndex(parent),
        ReadTarget::SharedOwnerManagedIndex {
            parent,
            relation,
            owner,
            member,
        } => ReadView::SharedOwnerManagedIndex(parent, relation, owner, member),
        ReadTarget::Entity { entity } => ReadView::Entity(entity),
        ReadTarget::Field {
            entity,
            aspect,
            field,
        } => ReadView::Field(entity, aspect, field),
        ReadTarget::Relation { relation, from, to } => ReadView::Relation(relation, from, to),
        ReadTarget::RelationField {
            relation,
            from,
            to,
            aspect,
            field,
        } => ReadView::RelationField(relation, from, to, aspect, field),
    }
}
impl PartialEq for ReadTarget {
    fn eq(&self, other: &Self) -> bool {
        comparison();
        view(self) == view(other)
    }
}

impl Ord for ReadTarget {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        comparison();
        view(self).cmp(&view(other))
    }
}

impl PartialOrd for ReadTarget {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
