//! Every way a draft can move one parcel, landed by a gesture and a merge.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Wave {
    /// Both bays settle together.
    Same,
    /// The bay that takes the parcel asks for it a wave late.
    LateClaim,
    /// The bay that drops the parcel does so a wave late.
    LateDrop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Link {
    Never,
    /// Before the draft, which then dropped the parcel and the link.
    Before,
    /// In the draft, on the parcel it restored.
    Draft,
    /// On main, while the draft was open.
    Main,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    from: usize,
    /// No bay takes the parcel again.
    to: Option<usize>,
    delete: bool,
    wave: Wave,
    link: Link,
    /// The draft ends with a plan that still states the parcel's birth.
    restate: bool,
    gesture: bool,
}

impl Case {
    fn all(waves: &[Wave]) -> Vec<Self> {
        let mut all = Vec::new();
        for bits in 0..1 << 4 {
            let [from, delete, restate, gesture] = [1, 2, 4, 8].map(|bit| bits & bit != 0);
            for to in [None, Some(0), Some(1)] {
                for &wave in waves {
                    for link in [Link::Never, Link::Before, Link::Draft, Link::Main] {
                        all.push(Self {
                            from: usize::from(from),
                            to,
                            delete,
                            wave,
                            link,
                            restate,
                            gesture,
                        });
                    }
                }
            }
        }
        // A deleted bay takes nothing back and has no later wave. Without a
        // second bay there is no claim to state, delay or link in the draft.
        all.retain(|case| {
            !(case.delete && (case.to == Some(case.from) || case.wave == Wave::LateDrop))
                && (case.to.is_some()
                    || (case.restate && case.wave != Wave::LateClaim && case.link != Link::Draft))
        });
        all
    }

    /// What landed, if it is not what the draft promised.
    fn fault<P: Depot>(self) -> Option<String> {
        let first = match self.wave {
            Wave::LateDrop => "~here=thing",
            Wave::Same | Wave::LateClaim => "here=thing",
        };
        let site = Site::<P>::new([0, 1].map(|bay| if bay == self.from { first } else { "" }));
        let parcel = site.only();
        let name = site.held()[0].3;
        if self.link == Link::Before {
            site.take(Step::Tag(parcel));
        }
        let mut steps = vec![match (self.delete, self.wave) {
            (true, _) => Step::Delete(self.from),
            (false, Wave::LateDrop) => Step::Crated(self.from, first),
            (false, _) => Step::Plan(self.from, ""),
        }];
        if let Some(to) = self.to {
            let (step, omit) = match self.wave {
                Wave::LateClaim => (Step::Crated(to, "^there=thing"), "^there"),
                Wave::LateDrop if to == self.from => {
                    (Step::Plan(to, "~here=thing ^there=thing"), "~here ^there")
                }
                Wave::Same | Wave::LateDrop => (Step::Plan(to, "there=thing"), "there"),
            };
            steps.push(step);
            if self.link == Link::Draft {
                steps.extend([Step::Tag(parcel), Step::Pin(parcel)]);
            }
            if !self.restate {
                steps.push(Step::Plan(to, omit));
            }
        }
        let main: &[_] = match self.link {
            Link::Main => &[Step::Tag(parcel)],
            Link::Never | Link::Before | Link::Draft => &[],
        };
        if let Err(refused) = site.land(&steps, main, self.gesture) {
            return Some(format!("{self:?}: {refused:?}"));
        }
        let tagged = matches!(self.link, Link::Draft | Link::Main);
        let landed = self
            .to
            .map(|to| (parcel.id(), to as u64, "there".to_string(), name, tagged));
        let pin = site.s.pin().unwrap();
        let end = pin.resolve_name(name.unwrap(), NameSelection::Exact);
        let resolves = match end.unwrap() {
            ResolvedName::Exact(id) => landed.is_some() && id == parcel.id(),
            ResolvedName::Retired { .. } => landed.is_none(),
            ResolvedName::Plural(_) | ResolvedName::Ambiguous { .. } => false,
        };
        let edge = pin.edge::<TagsParcel>(site.warehouse, parcel).unwrap();
        let linked = edge == (tagged && landed.is_some());
        let held = site.held();
        (!resolves || !linked || held != Vec::from_iter(landed))
            .then(|| format!("{self:?}: {held:?}, resolves {resolves}, linked {linked}"))
    }
}

#[test]
fn a_parcel_lands_as_drafted_whatever_wave_drops_or_takes_it() {
    let cases = Case::all(&[Wave::Same, Wave::LateClaim, Wave::LateDrop]);
    let faults: Vec<_> = cases.iter().filter_map(|c| c.fault::<Waves>()).collect();
    assert!(faults.is_empty(), "{}", report(&cases, &faults));
}

#[test]
fn a_parcel_lands_as_drafted_whatever_height_drops_or_takes_it() {
    let cases = Case::all(&[Wave::Same]);
    let faults: Vec<_> = cases.iter().filter_map(|c| c.fault::<Heights>()).collect();
    assert!(faults.is_empty(), "{}", report(&cases, &faults));
}

fn report(cases: &[Case], faults: &[String]) -> String {
    let (of, each) = (cases.len(), faults.join("\n"));
    format!("{} of {of} cases:\n{each}", faults.len())
}
