//! One refused read, armed by a court for its thread's next producer run, and
//! the reason it was refused.
use std::any::Any;
use std::cell::{Cell, RefCell};

use worth_query_decl::facade::{application_schema::fragment::*, WorthQuerySchema};
use worth_query_host::facade::primary_graph::{
    FragmentDenial, ObservedEntity, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryInvariantDecisionPlanDenialKind, WorthQueryInvariantProjectionTraversalDenial,
    WorthQueryInvariantProjectionTraversalDenialKind,
};

use super::reading::{elements, Door};
use super::schema::*;

/// A fragment the program's schema does not install.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, name = "producer_fragment_dx_elsewhere", bindings = Codecs, members())]
pub struct Elsewhere;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    /// A record the operation declares no read of.
    Undeclared,
    /// The sketch another Home last read through the same door.
    SketchOfAnotherHome,
    /// A sketch no Home holds.
    AbsentSketch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Armed {
    Capture(Fault),
    /// The capture opens a fragment its schema does not install.
    AbsentFragment,
    Predecessor(Fault),
    /// The predecessor is read under an operation that declares no case read.
    NarrowPredecessor,
}

/// Why a fault was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refused {
    Undeclared,
    Foreign,
    Absent,
    NotInstalled,
}

impl Armed {
    pub fn is_capture(&self) -> bool {
        matches!(self, Self::Capture(_) | Self::AbsentFragment)
    }
}

thread_local! {
    static ARMED: RefCell<Option<Armed>> = const { RefCell::new(None) };
    static REFUSED: Cell<Option<Refused>> = const { Cell::new(None) };
    static KEPT: RefCell<Vec<Box<dyn Any>>> = const { RefCell::new(Vec::new()) };
}

pub fn arm(armed: Armed) {
    ARMED.set(Some(armed));
    REFUSED.set(None);
}

/// Takes the armed fault `matches` accepts: each fault happens once.
pub fn take(matches: impl FnOnce(&Armed) -> bool) -> Option<Armed> {
    ARMED.with_borrow_mut(|armed| armed.take_if(|armed| matches(armed)))
}

/// Notes why `refusal` was refused.
pub fn note(refusal: &(dyn std::error::Error + 'static)) {
    let mut cause = Some(refusal);
    let met = loop {
        let Some(found) = cause else {
            panic!("an armed fault meets no other refusal: {refusal:?}");
        };
        if let Some(met) = refused(found) {
            break met;
        }
        cause = found.source();
    };
    REFUSED.set(Some(met));
}

fn refused(cause: &(dyn std::error::Error + 'static)) -> Option<Refused> {
    use WorthQueryInvariantDecisionPlanDenialKind as Plan;
    use WorthQueryInvariantProjectionTraversalDenialKind as Traversal;
    if let Some(denial) = cause.downcast_ref::<WorthQueryInvariantProjectionTraversalDenial>() {
        return match denial.kind() {
            Traversal::UndeclaredDecisionTarget => Some(Refused::Undeclared),
            Traversal::ForeignIdentity => Some(Refused::Foreign),
            _ => None,
        };
    }
    if let Some(denial) = cause.downcast_ref::<WorthQueryInvariantDecisionPlanDenial>() {
        return match denial.kind() {
            Plan::UndeclaredDecisionTarget => Some(Refused::Undeclared),
            Plan::ForeignIdentity => Some(Refused::Foreign),
            Plan::FieldNotInstalled => None,
        };
    }
    match cause.downcast_ref::<FragmentDenial>()? {
        FragmentDenial::NotInstalled { .. } => Some(Refused::NotInstalled),
        FragmentDenial::Resolution(_) => Some(Refused::Absent),
        _ => None,
    }
}

/// Why the armed fault was refused. Panics unless it happened.
pub fn met() -> Refused {
    REFUSED.take().expect("the armed fault met its refusal")
}

/// Keeps a sketch read at `Basis` for another Home's run to present.
pub fn keep<Basis: 'static>(sketch: ObservedEntity<Sketch, Basis>) {
    KEPT.with_borrow_mut(|kept| {
        kept.retain(|held| !held.is::<ObservedEntity<Sketch, Basis>>());
        kept.push(Box::new(sketch));
    });
}

/// Meets `fault`'s refusal through `view`.
pub fn meet<Basis: 'static>(
    view: &mut Door<'_, Basis>,
    sketch: &ObservedEntity<Sketch, Basis>,
    fault: Fault,
) -> FragmentDenial {
    let met = match fault {
        Fault::Undeclared => view.read(sketch, StampFacts, &mut |_, _| Ok(())).map(drop),
        Fault::SketchOfAnotherHome => KEPT.with_borrow(|kept| {
            let foreign = kept
                .iter()
                .find_map(|held| held.downcast_ref::<ObservedEntity<Sketch, Basis>>())
                .expect("another Home's run kept its sketch");
            elements(view, foreign).map(drop)
        }),
        Fault::AbsentSketch => {
            let id = SketchRow::COL.id.checked().expect("the id is a column");
            view.resolve(id, 999).map(drop)
        }
    };
    met.expect_err("the read is refused")
}
