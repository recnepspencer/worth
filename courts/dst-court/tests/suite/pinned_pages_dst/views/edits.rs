//! Writes to the home: edits of a branch, gestures worked on and adopted
//! or cancelled, and edits that race the held views.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use dst_court::Rng;
use worth_home::{Receipt, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{cluster_of, Error};
use worth_value::Value;

use super::super::Finish;
use super::held::{Held, Rows};
use super::{must, Crash, Desk, BODY, NOTE, ROWS, SCOPE, SECRET};

fn text(rng: &mut Rng) -> Arc<str> {
    let len = rng.range(200, 900) as usize;
    let letters = rng.bytes(len).into_iter();
    let letters = letters.map(|byte| char::from(b'a' + byte % 26));
    letters.collect::<String>().into()
}

impl Desk {
    /// Writes one to three notes of `rows`, or deletes one, on `branch`.
    fn write(&self, rng: &mut Rng, branch: BranchId, rows: &mut Rows) -> Result<Receipt, Error> {
        let mut gone = None;
        let mut put = BTreeMap::new();
        if rng.chance(1, 5) && !rows.is_empty() {
            gone = rows.keys().nth(rng.index(rows.len())).copied();
        } else {
            for _ in 0..rng.range(1, 3) {
                let note = EntityId::new(NOTE, 1 + rng.below(ROWS), 0);
                put.insert(note, [text(rng), text(rng)]);
            }
        }
        let held = std::mem::take(rows);
        let written = self.home().act(branch, |tx| {
            if let Some(note) = gone {
                tx.delete(note)?;
            }
            for (note, texts) in &put {
                if !held.contains_key(note) {
                    tx.insert(*note, cluster_of(SCOPE), SCOPE)?;
                }
                for (aspect, text) in [BODY, SECRET].into_iter().zip(texts) {
                    tx.put(*note, aspect, vec![Value::text(text.clone())])?;
                }
            }
            Ok(())
        });
        rows.extend(held.into_iter().filter(|(note, _)| Some(*note) != gone));
        rows.extend(put);
        written.map(|((), receipt)| receipt)
    }

    pub(super) fn edit(&mut self, rng: &mut Rng, branch: BranchId) -> Result<(), Crash> {
        let mut rows = (*self.lines[&branch].head().1).clone();
        let written = self.write(rng, branch, &mut rows);
        let rows = Arc::new(rows);
        let receipt = must(written, self.after(Some(branch), &rows), "an edit")?;
        let line = self.lines.get_mut(&branch).expect("a live branch");
        line.land(&receipt, rows);
        Ok(())
    }

    /// Works on a gesture with a view of it, then adopts or cancels it.
    pub(super) fn gesture(&mut self, rng: &mut Rng, parent: BranchId) -> Result<(), Crash> {
        let gesture = must(self.home().begin_gesture(parent, None), None, "a gesture")?;
        let mut rows = (*self.lines[&parent].head().1).clone();
        for _ in 0..rng.range(1, 3) {
            must(self.write(rng, gesture, &mut rows), None, "a gesture edit")?;
        }
        let rows = Arc::new(rows);
        let head = must(self.home().branch(gesture), None, "a gesture's head")?.head();
        let history = [(head, rows.clone())];
        self.views
            .push(Held::open(self.home(), (gesture, &history), true)?);
        if rng.chance(1, 3) {
            return must(self.home().cancel_gesture(gesture), None, "a cancel").map(drop);
        }
        let adopted = self
            .home()
            .adopt_gesture(gesture, ReplayActor::System, None);
        let receipt = must(adopted, self.after(Some(parent), &rows), "an adoption")?;
        let line = self.lines.get_mut(&parent).expect("a live branch");
        line.land(&receipt, rows);
        Ok(())
    }

    /// Views read on their own threads while this one edits and checkpoints.
    pub(super) fn race(&mut self, rng: &mut Rng) -> Result<(), Crash> {
        let views = std::mem::take(&mut self.views);
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let reading: Vec<_> = (views.iter())
                .map(|held| {
                    scope.spawn(|| {
                        while !done.load(Ordering::Acquire) {
                            held.check()?;
                        }
                        Ok(())
                    })
                })
                .collect();
            let finish = Finish(&done);
            let written = (0..rng.range(1, 3)).try_for_each(|_| {
                let branch = self.branch(rng);
                self.edit(rng, branch)?;
                if rng.chance(1, 2) {
                    must(self.home().reclaim_pages(), None, "a racing reclaim").map(drop)
                } else {
                    must(self.home().checkpoint(), None, "a racing checkpoint").map(drop)
                }
            });
            drop(finish);
            let read = reading
                .into_iter()
                .map(|held| held.join().expect("a reader finishes"));
            let read = read.fold(Ok(()), Result::and);
            written.and(read)
        })?;
        self.views = views;
        self.coverage.note("view race");
        Ok(())
    }
}
