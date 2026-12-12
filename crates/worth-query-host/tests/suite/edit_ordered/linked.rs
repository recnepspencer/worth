//! The edges and rows seen by an ordered edit belong to one attempt.
use super::super::fixture::{clock, principal, EDITOR, HOME};
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthSchema};
use worth_query_host::{
    Acted, CursorKey, Error, ExecutionRequestPolicy, Home, HomeConfig, RamDisk, RamMedia, Run,
};

#[derive(WorthSchema)]
#[worth(entity = "records.entry")]
pub struct Entry {
    pub number: i64,
    #[worth(sensitive)]
    pub note: i64,
}

fn entry(number: i64) -> Entry {
    Entry { number, note: 19 }
}

#[derive(WorthSchema)]
#[worth(relation = "records.link", from = Entry, to = Entry, on_delete = detach, cross_context)]
pub struct Link;

#[derive(WorthAction)]
#[worth(action = "records.change", writes(Entry, Link))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "records",
    entities: [Entry],
    relations: [Link],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Records> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .workers(ExecutionRequestPolicy::Automatic(2.try_into().unwrap()));
    Home::open(RamMedia::new(disk), config).unwrap().0
}

#[test]
fn adjacency_sees_own_writes_in_both_directions_and_marks_omissions() {
    let home = open(&RamDisk::new());
    let actor = principal(&home, "writer", EDITOR);
    let editor = home.session(actor).unwrap();
    editor
        .act::<Change, _>(Run::Fresh, actor, None, |d| {
            let root = d.insert(entry(0))?;
            let leaf = d.insert(entry(1))?;
            d.relate::<Link>(root, leaf)?;
            d.edit_ordered(
                &[false, true],
                |view, &read| {
                    let out = view.neighbors::<Link>(root, 1)?;
                    assert!(!out.truncated());
                    assert!(view.neighbors::<Link>(root, 0)?.truncated());
                    assert!(view.neighbors::<Link>(leaf, 0)?.steps().is_empty());
                    assert_eq!(view.neighbors_in::<Link>(leaf, 1)?.steps()[0].1.id()?, root);
                    Ok::<_, Error>((read, out.steps()[0].1.view()?.number))
                },
                |stage, (read, n)| {
                    if read {
                        assert_eq!(n, 7);
                    } else {
                        stage.set(leaf, Entry::NUMBER, 7)?;
                    }
                    Ok(())
                },
            )?;
            d.delete(leaf)?;
            d.edit_ordered(
                &[()],
                |view, _| Ok(view.neighbors::<Link>(root, 0)?.truncated()),
                |_, omitted| {
                    assert!(!omitted);
                    Ok::<_, Error>(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
}
