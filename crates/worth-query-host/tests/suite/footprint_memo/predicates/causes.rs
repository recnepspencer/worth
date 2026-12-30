use super::shop::{pages, probe};
use super::*;
use worth_query_decl::{WorthBinaryValue, WorthQuestion};
use worth_query_host::EntityId;

/// What the low solids or those in the region add up to, for a note.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "shop.noting")]
pub struct Noting {
    on: EntityRef<Note>,
    pages: bool,
}

impl WorthQuestion for Noting {
    fn about(&self) -> Option<EntityId> {
        Some(self.on.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "shop.noted", evaluation = fresh, question = Noting, publishes = Note::NUMBER, output = u64, reads(Solid::AREA, Solid::HEIGHT))]
pub struct Noted;

pub(super) fn noted(r: &Confined<'_, Shop, Noted>, asked: &Noting) -> Result<u64, Error> {
    match asked.pages {
        true => pages(r),
        false => probe(r),
    }
}

#[test]
fn persisted_causes_follow_only_disclosed_spatial_and_ordered_hits() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let (near, far, spatial, ordered) = edit(&editor, |d| {
        Ok((
            d.insert(solid(0., 3))?,
            d.insert(solid(50., 9))?,
            d.insert(Note { number: 3 })?,
            d.insert(Note { number: 30 })?,
        ))
    });
    let pin = editor.pin().unwrap();
    for (on, pages) in [(spatial, false), (ordered, true)] {
        let noted = home.save::<Noted>(&pin, Noting { on, pages });
        assert_eq!(noted.unwrap(), 3);
    }
    let inspect = |pin: &PinnedSnapshot<Shop>| {
        let budget = worth_query_host::CausalBudget {
            max_depth: 2,
            max_nodes: 10,
        };
        let spatial = (spatial.id(), Note::NUMBER.id());
        let mut outputs = [spatial, (ordered.id(), Note::NUMBER.id())];
        outputs.sort();
        assert_eq!(
            pin.impact(near, Solid::HEIGHT, budget).unwrap().derived,
            outputs
        );
        assert_eq!(
            pin.impact(near, Solid::AREA, budget).unwrap().derived,
            [spatial]
        );
        assert!(pin
            .impact(far, Solid::HEIGHT, budget)
            .unwrap()
            .derived
            .is_empty());
        assert!(pin
            .impact(far, Solid::AREA, budget)
            .unwrap()
            .derived
            .is_empty());
        let tree = pin
            .why_derived(ordered, Note::NUMBER, budget)
            .unwrap()
            .unwrap();
        assert_eq!(tree.edges, [(tree.root, (near.id(), Solid::HEIGHT.id()))]);
        tree
    };
    let before = inspect(&pin);
    drop((pin, editor));
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let editor = home.session(who).unwrap();
    assert_eq!(inspect(&editor.pin().unwrap()), before);
    edit(&editor, |d| d.set(near, Solid::HEIGHT, 10));
    let now = editor.pin().unwrap();
    assert!(now
        .why_derived(
            ordered,
            Note::NUMBER,
            worth_query_host::CausalBudget {
                max_depth: 2,
                max_nodes: 10
            }
        )
        .unwrap()
        .is_none());
}
