//! Liveness-aware canonical locator prefix shared by structural source facts.
use super::*;

pub(super) fn encode<E>(
    index: usize,
    poll: &mut dyn FnMut() -> Result<(), E>,
    write_locator: impl FnOnce(&mut dyn std::fmt::Write) -> std::fmt::Result,
    append: impl FnOnce(
        &mut Vec<CanonicalBasisEntry>,
        &str,
        &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<(), E>,
) -> Result<Vec<CanonicalBasisEntry>, E> {
    struct Locator<'a, E> {
        text: String,
        poll: &'a mut dyn FnMut() -> Result<(), E>,
        error: Option<E>,
    }
    impl<E> std::fmt::Write for Locator<'_, E> {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            if let Err(error) = (self.poll)() {
                self.error = Some(error);
                return Err(std::fmt::Error);
            }
            self.text.push_str(text);
            Ok(())
        }
    }
    let mut locator = Locator {
        text: String::new(),
        poll,
        error: None,
    };
    if write_locator(&mut locator).is_err() {
        return Err(locator
            .error
            .expect("the String locator writer refuses only its liveness callback"));
    }
    let mut entries = Vec::new();
    let prefix = format!("fact.{index}");
    push(
        &mut entries,
        format!("{prefix}.locator"),
        CanonicalBasisEntryKind::Locator,
        text(locator.text),
    );
    append(&mut entries, &prefix, poll)?;
    Ok(entries)
}
