//! Search by typing, as in a select, a menu, a table and a tree.
use crate::{Cx, Task, Value};
use std::time::Duration;

/// How long typed letters belong to one search.
const SEARCH: Duration = Duration::from_secs(1);

/// Letters that were typed shortly after each other.
#[derive(Clone, Default)]
pub(super) struct Typed {
    text: Value<String>,
    /// Ends the search.
    forget: Value<Option<Task>>,
}
impl Typed {
    /// Whether a space belongs to the search now.
    pub fn is_active(&self) -> bool {
        self.text.with(|text| !text.is_empty())
    }
    /// The next of `count` entries for which `fits` is true with the typed letters, which are lower
    /// case. The same letter again and again goes through all entries that start with it.
    pub fn find<V: 'static>(
        &self,
        letter: char,
        from: Option<usize>,
        count: usize,
        fits: impl Fn(usize, &str) -> bool,
        cx: &mut Cx<'_, V>,
    ) -> Option<usize> {
        let text = self.text.clone();
        let end = cx.after(SEARCH, move |_, _| text.set(String::new()));
        self.forget.update(|task| *task = Some(end));
        let letter: String = letter.to_lowercase().collect();
        let typed = self.text.get() + &letter;
        let search = |typed: &str, is_next: bool| {
            let from = from.map_or(0, |at| at + usize::from(is_next));
            let mut places = (from..from + count).map(|at| at % count);
            places.find(|at| fits(*at, typed))
        };
        let found = search(&typed, typed == letter);
        // Without a result, the letter starts a new search.
        let (typed, found) = match found {
            None if typed != letter => (letter.clone(), search(&letter, true)),
            found => (typed, found),
        };
        self.text.set(typed);
        found
    }
}
