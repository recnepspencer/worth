//! C6, what a merge preview lands: twin homes fork a review branch from
//! the same history, and on it edit a public item, link it to another
//! public item and open a debit under a public account (an owner edge).
//! In the second twin a sealed item the reader may not read exists too:
//! the review branch edits it, links a sealed item the reader was granted
//! to it and files it in a sealed folder it creates. A reader previewing
//! the merge sees each landed value before, at the source and after, and
//! each landed edge both of whose ends it may read; the hidden twin's
//! landing is identical to the plain one's.

use std::sync::Arc;

use worth_query_host::{
    Ability, Acted, DisclosedField, EntityId, GrantTarget, LandedEdge, LandedRow, RamDisk,
    Resolutions, Run, Value, MAIN,
};

use super::super::governed_home::{
    self, administer, administrator, allow, Account, Debit, Edit, FiledIn, Folder, Item, Linked,
    SetClock, LIFECYCLE, OPEN, SEALED, START,
};

/// What the reader previews in one twin, and the public ids it knows.
struct Landed {
    rows: Vec<LandedRow>,
    edges: Vec<LandedEdge>,
    public: Public,
    sealed: Option<EntityId>,
}

struct Public {
    edited: EntityId,
    linked: EntityId,
    account: EntityId,
    debit: EntityId,
}

#[test]
fn a_preview_lands_disclosed_values_and_edges_both_of_whose_ends_it_reads() {
    let landed = preview(false);
    let Public {
        edited,
        linked,
        account,
        debit,
    } = landed.public;
    let amount = |field: Option<&DisclosedField>| field.and_then(DisclosedField::value).cloned();
    let item = (landed.rows.iter())
        .find(|row| (row.entity, row.field) == (edited, "amount"))
        .expect("the edited item's amount lands");
    assert_eq!(amount(item.before.as_ref()), Some(Value::Int(1)));
    assert_eq!(amount(item.source.as_ref()), Some(Value::Int(5)));
    assert_eq!(amount(item.after.as_ref()), Some(Value::Int(5)));
    let costs = (landed.rows.iter()).filter(|row| row.field == "cost");
    let withheld = |side: &Option<DisclosedField>| {
        side.as_ref()
            .is_none_or(|field| *field == DisclosedField::Withheld)
    };
    assert!(
        costs
            .into_iter()
            .all(|row| withheld(&row.before) && withheld(&row.source) && withheld(&row.after)),
        "cost is sensitive"
    );
    let opened = (landed.rows.iter())
        .find(|row| row.entity == debit)
        .expect("the debit lands");
    assert_eq!(
        (opened.before.is_none(), opened.after.is_some()),
        (true, true)
    );
    let mut ends: Vec<_> = (landed.edges.iter())
        .map(|edge| (edge.from, edge.to, edge.added))
        .collect();
    ends.sort_unstable();
    let mut expected = vec![(edited, linked, true), (account, debit, true)];
    expected.sort_unstable();
    assert_eq!(
        ends, expected,
        "the link and the owner edge: {:?}",
        landed.edges
    );
}

#[test]
fn a_hidden_landing_never_moves_the_public_preview() {
    let (plain, hiding) = (preview(false), preview(true));
    let sealed = hiding.sealed.expect("the hiding twin seals an item");
    let mentions = |edge: &LandedEdge| edge.from == sealed || edge.to == sealed;
    assert!(!hiding.rows.iter().any(|row| row.entity == sealed));
    assert!(!hiding.edges.iter().any(mentions));
    assert_eq!(
        format!("{:?} {:?}", plain.rows, plain.edges),
        format!("{:?} {:?}", hiding.rows, hiding.edges),
        "twin non-interference: the landing differs"
    );
}

/// The reader's landing previewing the review branch, in the plain twin
/// or the hiding one.
fn preview(hiding: bool) -> Landed {
    let clock = Arc::new(SetClock::at(START));
    let home = governed_home::open(&RamDisk::new(), &clock);
    let admin = administrator(&home, MAIN);
    let reader = governed_home::register(&home, "reader");
    let open = GrantTarget::Scope(OPEN);
    allow(&home, "reader open", reader, &[Ability::Read], open);
    allow(
        &home,
        "reader main",
        reader,
        LIFECYCLE,
        GrantTarget::Branch(MAIN),
    );
    let author = home.session(admin).expect("a session opens");
    let (history, _) = author
        .act::<Edit, _>(Run::Fresh, admin, None, |w| {
            let public = w.in_scope(OPEN);
            let edited = public.insert(Item { amount: 1, cost: 1 })?;
            let linked = public.insert(Item { amount: 1, cost: 1 })?;
            let account = public.insert(Account { label: 1 })?;
            let shown = w.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?;
            let sealed = match hiding {
                true => Some(w.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?),
                false => None,
            };
            Ok((edited, linked, account, shown, sealed))
        })
        .and_then(Acted::executed)
        .expect("the history lands");
    let (edited, linked, account, shown, sealed) = history;
    let granted = GrantTarget::Entity(shown.id());
    allow(&home, "reader shown", reader, &[Ability::Read], granted);
    let review = author.branches().create("review").expect("forks");
    administer(&home, admin, review);
    let enter = GrantTarget::Branch(review);
    allow(&home, "reader review", reader, &[Ability::Enter], enter);
    author.branches().switch(review).expect("switches");
    let (debit, _) = author
        .act::<Edit, _>(Run::Fresh, admin, None, |w| {
            w.set(edited, Item::AMOUNT, 5)?;
            w.relate::<Linked>(edited, linked)?;
            let debit = w
                .in_scope(OPEN)
                .insert_owned(account, Debit { slot: 0, amount: 3 })?;
            if let Some(sealed) = sealed {
                w.set(sealed, Item::AMOUNT, 9)?;
                w.relate::<Linked>(shown, sealed)?;
                let folder = w.in_scope(SEALED).insert(Folder { label: 1 })?;
                w.relate::<FiledIn>(sealed, folder)?;
            }
            Ok(debit)
        })
        .and_then(Acted::executed)
        .expect("the review edits land");
    let session = home.session(reader).expect("a session opens");
    let review = (session.branches())
        .preview_merge(review, &Resolutions::new())
        .expect("previews");
    Landed {
        rows: review.landed_values().expect("no conflict").to_vec(),
        edges: review.landed_edges().expect("no conflict").to_vec(),
        public: Public {
            edited: edited.id(),
            linked: linked.id(),
            account: account.id(),
            debit: debit.id(),
        },
        sealed: sealed.map(|sealed| sealed.id()),
    }
}
