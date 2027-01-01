use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth::platform::Writes;
use worth::prelude::*;

#[derive(WorthEntity)]
#[worth(name = "ledger.book")]
pub struct Book {
    pub edition: i64,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.entry", owned_by = Book, key = number)]
pub struct Entry {
    pub number: u64,
}

#[derive(WorthIndex)]
#[worth(name = "ledger.by_number", on = Entry, ordered(number))]
pub struct ByNumber;

#[derive(WorthAction)]
#[worth(name = "ledger.open", writes(Book, Entry), probes(ByNumber))]
pub struct OpenBook {
    pub number: u64,
}

#[derive(WorthAction)]
#[worth(name = "ledger.copy", writes(Book, Entry), probes(ByNumber))]
pub struct CopyEntry {
    pub original: EntityRef<Entry>,
}

program! {
    pub struct Ledger;
    name: "ledger",
    declare: [Book, Entry, ByNumber, OpenBook, CopyEntry],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

trait SharedHelper: Writes<Entry> + worth::platform::Probes<ByNumber> {}
impl SharedHelper for OpenBook {}
impl SharedHelper for CopyEntry {}

fn add_entry(
    draft: &mut Draft<'_, Ledger, impl SharedHelper>,
    book: EntityRef<Book>,
    number: u64,
    expected: usize,
) -> Result<EntityRef<Entry>, Error> {
    let entry = draft.insert_owned(book, Entry { number })?;
    draft.edit_ordered(
        &[number],
        |view, &n| {
            let all = view.probe::<ByNumber>(OrderedProbe::exact(n))?;
            let local = view.probe_owned::<ByNumber>(book, OrderedProbe::exact(n))?;
            Ok::<_, Error>((all.len(), local))
        },
        |_, (count, local)| {
            assert_eq!(count, expected);
            let [hit] = local.as_slice() else {
                return Err(Error::not_found_entity(entry.id()));
            };
            assert_eq!(hit.id()?, entry);
            Ok(())
        },
    )?;
    Ok(entry)
}

impl InstalledAction<Ledger> for OpenBook {
    type Made = EntityRef<Entry>;
    type Refusal = Error;

    fn apply(d: &mut Draft<'_, Ledger, Self>, input: Self, _: &()) -> Result<Self::Made, Error> {
        let book = d.insert(Book { edition: 1 })?;
        add_entry(d, book, input.number, 1)
    }
}

impl InstalledAction<Ledger> for CopyEntry {
    type Made = EntityRef<Entry>;
    type Refusal = Error;

    fn apply(d: &mut Draft<'_, Ledger, Self>, input: Self, _: &()) -> Result<Self::Made, Error> {
        let number = d
            .read_field(input.original, Entry::NUMBER)?
            .ok_or_else(|| Error::not_found_entity(input.original.id()))?;
        let book = d.insert(Book { edition: 2 })?;
        add_entry(d, book, number, 2)
    }
}

#[role(
    name = "ledger.editor",
    main(Enter, Commit, Read, Write),
    Book(Read, Write),
    Entry(Read, Write)
)]
pub struct Editor;

#[test]
fn two_actions_share_global_and_owner_scoped_probes() -> Result<(), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]));
    let (home, _) = HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let session = home.session(home.enroll("editor", Editor)?)?;
    let original = session.act(OpenBook { number: 12 })?;
    let copy = session.act(CopyEntry { original })?;
    assert_ne!(original, copy);
    assert_eq!(session.pin()?.row(copy)?.number, 12);
    Ok(())
}

// These calls must type-check using only the named public bounds.
#[expect(
    dead_code,
    reason = "compile generic callers without installing a program for each read set"
)]
mod declared_permissions {
    use super::{Book, ByNumber, Entry};
    use crate::suite::faces::{Face, FaceKey};
    use worth::open::ProducerStop;
    use worth::platform as p;
    use worth::prelude::*;

    fn scoped<C: p::Includes<S>, S: p::WorthReadSet + p::ReadsField<E, I>, E: p::JoinEnd, I>(
        reads: &mut ProducerReads<'_, C>,
        row: E::Ref,
        field: p::FieldRef<E, u64, I>,
    ) -> Result<u64, ProducerStop> {
        reads
            .scoped::<S>()
            .with_work(|r, _| r.read_field(row, field))
    }

    fn formula<C, E: WorthEntity, I>(
        reads: &mut ProducerReads<'_, C>,
        row: EntityRef<E>,
        field: p::FieldRef<E, FormulaField<u64>, I>,
    ) -> Result<Option<u64>, ProducerStop>
    where
        C: p::ReadsPresence<E> + p::EvaluatesField<E, I>,
    {
        if reads.exists(row)? {
            reads.formula_value(row, field)
        } else {
            Ok(None)
        }
    }

    fn earlier<C, I>(
        reads: &mut ProducerReads<'_, C>,
        book: EntityRef<Book>,
        field: p::FieldRef<Entry, u64, I>,
    ) -> Result<(), ProducerStop>
    where
        C: p::Ranked
            + p::EarlierPresence<Entry>
            + p::ReadsEarlierField<Entry, I>
            + p::ProbesEarlier<ByNumber>,
    {
        let mut earlier = reads.earlier();
        for row in earlier.probe::<ByNumber>(book, OrderedProbe::exact(12))? {
            if earlier.exists(row)? {
                earlier.read_field(row, field)?;
            }
        }
        Ok(())
    }

    fn outputs<C, W>(
        reads: &mut ProducerReads<'_, C>,
        subject: impl p::SubjectRef<W, p::Producer, Subject = W::Subject> + Copy,
    ) -> Result<(), ProducerStop>
    where
        W: p::SettledProducer,
        C: p::Ranked + p::Uses<W> + p::UsesEarlier<W>,
    {
        reads.output::<W>(subject)?;
        reads.earlier().output::<W>(subject)?;
        Ok(())
    }

    fn links<C, R: WorthRelation, I>(
        reads: &mut ProducerReads<'_, C>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        field: p::FieldRef<R::To, u64, I>,
    ) -> Result<(), ProducerStop>
    where
        C: p::ReadsOutgoing<R> + p::ReadsIncoming<R> + p::ReadsLinked<(R,), I>,
    {
        reads.outgoing::<R>(from)?;
        reads.incoming::<R>(to)?;
        reads.linked_field::<R, _, _>(from, field)?;
        Ok(())
    }

    fn precedence<C, R: WorthRelation, T: p::WorthReach<Over = R::From>>(
        reads: &mut ProducerReads<'_, C>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        other: EntityRef<R::From>,
    ) -> Result<(), ProducerStop>
    where
        C: p::ReadsPredecessor<R> + p::Probes<ByNumber> + p::Disputes<R> + p::Reaches<T>,
    {
        reads.predecessor::<R, ByNumber>(to, OrderedProbe::exact(12))?;
        if reads.reaches::<T>(from, other)? {
            reads.dispute_precedence::<R>(from, to)?;
        }
        Ok(())
    }

    fn members<C, G: p::MemberAddress>(
        reads: &mut ProducerReads<'_, C>,
        group: &G,
    ) -> Result<Vec<EntityRef<G::Row>>, ProducerStop>
    where
        C: p::SettledProducer<Subject: p::WorthSubject<Ref = G>>,
    {
        reads.members(group)
    }

    fn reduction<C: p::ReadsReduction<R>, R: p::WorthReduction>(
        reads: &mut ProducerReads<'_, C>,
        at: impl p::ReductionKey<R::Group>,
    ) -> Result<R::Summary, ProducerStop> {
        reads.read_reduction::<R>(at)
    }

    fn shared<C: p::SettledProducer + p::Shares<Q>, Q: p::WorthShared>(
        reads: &mut ProducerReads<'_, C>,
        input: &Q,
    ) -> Result<Q::Output, ProducerStop> {
        reads.shared(input)
    }

    fn names<C, S, D>(
        reads: &mut ProducerReads<'_, C>,
        id: EntityId,
        role: S::Role,
        side: &D,
    ) -> Result<(), ProducerStop>
    where
        C: p::ReadsNames<S>,
        S: p::WorthNamingScheme<Target: WorthEntity> + p::SplitsWith<D>,
        D: p::WorthNameDiscriminator<Role = S::Role>,
    {
        if let Some(name) = reads.name_of::<S>(id)? {
            reads.resolve_side::<S, D>(name, role, side)?;
        }
        Ok(())
    }

    fn prior_faces<C, I>(
        reads: &mut ProducerReads<'_, C>,
        rows: &RowSet<C>,
        field: p::FieldRef<Face, u64, I>,
    ) -> Result<(), ProducerStop>
    where
        C: p::WorthProducer + p::Departures<Face> + p::ReadsDeparting<Face, I> + p::Targets<Face>,
    {
        for prior in reads.departing::<Face>()? {
            rows.target::<Face>(FaceKey(prior.field(field)?))?;
        }
        Ok(())
    }

    fn followed<C, E: p::Follows<I>, I>(
        reads: &mut ProducerReads<'_, C>,
        row: EntityRef<E>,
        field: p::FieldRef<E, FollowRef<Face>, I>,
    ) -> Result<Followed<EntityRef<Face>>, ProducerStop>
    where
        C: p::ReadsField<E, I>,
    {
        reads.followed(row, field)
    }

    fn check<P, W: p::WorthCheck>(
        head: &ReadHead<P>,
        subject: impl p::SubjectRef<P, Subject = W::Subject>,
    ) -> Result<CheckVerdict, Error>
    where
        P: p::Declares<p::Producer, W>,
    {
        head.check::<W>(subject)
    }

    fn component<P, C: p::WorthComponents>(
        head: &ReadHead<P>,
        member: EntityRef<C::Member>,
    ) -> Result<Option<ComponentRef<C>>, Error>
    where
        P: p::Declares<p::Entity, C::Member>,
    {
        head.component_of::<C>(member)
    }

    fn child<P, E: p::ClassChild<Key: p::WorthKey>>(
        head: &ReadHead<P>,
        owner: EntityRef<E::Owner>,
        key: &E::Key,
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: p::Declares<p::Entity, E>,
    {
        use worth::ops::OpsReadExt;
        head.get_child::<E>(owner, key)
    }

    fn insert<P, A, R: p::InsertRow<Entity: p::WorthOwned>>(
        draft: &mut Draft<'_, P, A>,
        parent: EntityRef<<R::Entity as p::WorthOwned>::Parent>,
        row: R,
    ) -> Result<EntityRef<R::Entity>, Error>
    where
        P: p::ProgramScope + p::Declares<p::Entity, R::Entity>,
        A: p::Writes<R::Entity>,
    {
        draft.insert_owned(parent, row)
    }

    fn record<P, A, R: WorthRecord>(
        draft: &mut Draft<'_, P, A>,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        P: p::ProgramScope + p::Declares<p::Record, R>,
        R::Access: p::AdmitsReader<A, R>,
    {
        draft.record::<R>(key)
    }

    fn ask<P, A, T: p::WriteTarget<Row: p::WorthAnswer>>(
        draft: &mut Draft<'_, P, A>,
        subject: EntityRef<<T::Row as p::WorthAnswer>::Subject>,
    ) -> Result<EntityRef<T::Row>, Error>
    where
        P: p::ProgramScope
            + p::Declares<p::Entity, T::Row>
            + p::Declares<p::Entity, <T::Row as p::WorthAnswer>::Subject>
            + p::Declares<p::Producer, <T::Row as p::WorthAnswer>::Question>,
        A: p::Writes<T>,
    {
        Ok(draft.request_answer::<T>(subject)?.row())
    }

    fn part<P, M, A>(draft: &mut Draft<'_, P, A>)
    where
        P: p::ProgramScope + p::Contains<M>,
        M: p::WorthPart + p::ProjectResources<P>,
    {
        let _: Draft<'_, M, A> = draft.part::<M>();
    }

    fn push<P, A>(batch: &mut Batch<P>, action: A)
    where
        P: p::ProgramScope + p::Declares<p::Action, A>,
        A: InstalledAction<P, Refusal = Error> + p::BatchPolicy,
        A::Admission: p::Batchable<A>,
    {
        batch.push(action);
    }

    fn review<A: p::Approves>(
        plan: &Plan<A>,
    ) -> Result<<A::Review as p::WorthProducer>::Output, Error> {
        plan.review()
    }

    fn attachment<P, E: WorthEntity, B: p::BlobSlot, I>(
        head: &ReadHead<P>,
        id: EntityRef<E>,
        field: p::FieldRef<E, B, I>,
    ) -> Result<Option<p::host::BlobReader>, Error>
    where
        P: p::Declares<p::Entity, E>,
    {
        head.open_blob(id, field)
    }

    fn reveal<P, E: WorthEntity, S: p::SecretSlot, I>(
        session: &Session<P>,
        id: EntityRef<E>,
        field: p::FieldRef<E, S, I>,
        proof: &FreshAuthProof,
        keys: &dyn KeyProvider,
        kms: &KmsScope,
    ) -> Result<p::host::RevealedSecret<S::Plain>, Error>
    where
        P: p::ProgramScope + p::Declares<p::Entity, E>,
    {
        session.reveal(id, field, proof, keys, kms)
    }

    fn place<P, A, E: p::WorthPrincipal>(
        draft: &mut Draft<'_, P, A>,
        principal: EntityId,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: p::ProgramScope + p::Declares<p::Entity, E>,
        A: p::Writes<E>,
    {
        draft.place_principal(principal, row)
    }

    fn remove_link<P, A, R: p::IdentifiableRelation>(
        draft: &mut Draft<'_, P, A>,
        id: worth::ops::RelationId<R>,
    ) -> Result<(), Error>
    where
        P: p::ProgramScope + p::Declares<p::Relation, R>,
        A: p::Writes<R>,
    {
        draft.unrelate_identified(id)
    }

    fn require_and_attach<P, A, R: p::WorthAspect, G: p::WorthReferenceGate>(
        draft: &mut Draft<'_, P, A>,
        id: EntityRef<R::Of>,
        value: R,
    ) -> Result<(), Error>
    where
        P: p::ProgramScope + p::Declares<p::Record, R> + p::Declares<p::Entity, R::Of>,
        A: p::Writes<R>,
    {
        draft.require_unbroken::<G, _>(id)?;
        draft.set_aspect(id, Some(value))
    }

    fn effect_from_report<C: p::WorthObservedChannel, E: p::WorthEffect + From<C>>(
        bytes: &[u8],
    ) -> Result<(u64, u64, E), DeclarationError> {
        Ok((
            E::DESTINATION,
            E::OPERATION,
            C::decode_report(bytes)?.into(),
        ))
    }

    fn path_step<W: p::WorthPathProducer>(
        step: &worth::open::PathStep<'_, W>,
    ) -> EntityRef<W::Step> {
        step.step
    }

    fn picked<P, W, E: WorthEntity, F: p::NameField, I>(
        reads: &Reads<'_, P, W>,
        row: EntityRef<E>,
        field: p::FieldRef<E, F, I>,
    ) -> Result<worth::ops::Picked<<F::Scheme as p::WorthNamingScheme>::Target>, Error>
    where
        P: p::Declares<p::Entity, E>,
        F::Scheme: p::WorthNamingScheme<Target: WorthEntity>,
    {
        use worth::ops::OpsReadExt;
        reads.picked(row, field)
    }

    fn answer_part<P, A: p::FamilyAnswer>(
        head: &ReadHead<P>,
        answer: EntityRef<A>,
        key: <A::Part as p::FamilyPart>::Key,
    ) -> Result<EntityRef<A::Part>, Error>
    where
        P: p::Declares<p::Entity, A> + p::Declares<p::Entity, A::Part>,
    {
        use worth::ops::ReadHeadOpsExt;
        head.answer_family(answer)?;
        head.part_ref::<A::Part>(answer, key)
    }

    #[derive(WorthRelation)]
    #[worth(name = "ledger.includes", from = Book, to = Book, acyclic)]
    pub struct ContainsBook;

    #[derive(WorthFold)]
    #[worth(name = "ledger.editions", along = ContainsBook, node(Book::EDITION), summary = ExactSum<u64>)]
    pub struct Editions;

    fn fold<P, W: p::WorthProducer + p::ReadsFold<F>, F>(
        reads: &Reads<'_, P, W>,
        root: EntityRef<Book>,
    ) -> Result<Whole<F::Summary>, Demanded<W::Refusal>>
    where
        F: p::WorthFold<Along = ContainsBook, Audience = <Editions as p::WorthFold>::Audience>,
    {
        reads.fold::<F>(root)
    }
}
