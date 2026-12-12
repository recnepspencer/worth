//! A dock on the desk home, its wakes counted, and what it shows.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_devtools::{DevToolsDock, FieldCell, InspectorView, RowView, TransactionTapConfig};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, EntityId, Grant, GrantTarget, Home, HomeConfig, ManualClock, RamDisk, RamMedia,
    Rights, Session, Timestamp,
};

use super::fixture::{contractor, owner, Desk, Task, HOME};

/// A home, its two principals, and a dock nobody has refreshed yet.
pub struct Docked {
    pub home: Home<Desk>,
    pub owner: Session<Desk>,
    pub contractor: Session<Desk>,
    pub dock: DevToolsDock<Desk>,
    wakes: Arc<AtomicUsize>,
    clock: Arc<ManualClock>,
}

pub const START: i64 = 1_000_000;

impl Docked {
    pub fn new(config: TransactionTapConfig) -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(START)));
        let key = worth_query_host::CursorKey::new([7; 32]);
        let homes = HomeConfig::new(HOME, clock.clone(), key);
        let home = Home::<Desk>::open(RamMedia::new(&RamDisk::new()), homes)
            .expect("the desk home opens")
            .0;
        let (owner, contractor) = (owner(&home), contractor(&home));
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let wake = move || {
            counter.fetch_add(1, Ordering::SeqCst);
        };
        Self {
            dock: DevToolsDock::attach(&home, config, wake).expect("docks"),
            home,
            owner,
            contractor,
            wakes,
            clock,
        }
    }

    /// The wakes since the last call.
    pub fn woken(&self) -> usize {
        self.wakes.swap(0, Ordering::SeqCst)
    }

    pub fn advance(&self, micros: u64) {
        self.clock
            .advance(Duration::from_micros(micros))
            .expect("advances");
    }

    /// Grants `who` `rights` on `target` as `label`, shaped by `shape`.
    pub fn grant(
        &self,
        label: &str,
        who: EntityId,
        (rights, target): (&[Ability], GrantTarget),
        shape: impl FnOnce(Grant) -> Grant,
    ) {
        let governance = self.home.governance();
        let id = governance.grant_id(label.as_bytes());
        let grant = Grant::allow(id, who, Rights::of(rights), target);
        governance.grant(&shape(grant)).expect("grants");
    }

    pub fn revoke(&self, label: &str, target: GrantTarget) {
        let governance = self.home.governance();
        governance
            .revoke(target, governance.grant_id(label.as_bytes()))
            .expect("revokes");
    }

    /// Everything the dock shows, in each form it shows it.
    pub fn shown(&self) -> String {
        format!(
            "{}\n{}",
            self.dock.model().to_json(),
            self.dock.render_html()
        )
    }
}

pub fn view<P>(dock: &DevToolsDock<P>) -> &InspectorView {
    dock.model().view.as_ref().expect("the dock shows a view")
}

/// The task as `session` reads it, field by field.
pub fn row_view(session: &Session<Desk>, task: EntityRef<Task>) -> RowView {
    let row = session
        .pin()
        .expect("pins")
        .view(task)
        .expect("the row is visible");
    RowView::new("desk.task", task.id())
        .field("title", FieldCell::open(&row.title))
        .field("notes", FieldCell::open(&row.notes))
        .field("budget", FieldCell::disclosed(&row.budget))
        .field("pin", FieldCell::sealed(&row.pin))
}
