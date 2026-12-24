//! Finds changed functions, and those that the running application never calls again.
use super::{
    format,
    objects::{Contents, Failure, Object, Place, Running, is_entry, readable},
    wrapper::hash,
};
use std::collections::{HashMap, HashSet};

/// Hashes of functions, by readable name. Several crates can have a copy of a function.
#[derive(Debug, Default)]
pub(super) struct Code(HashMap<String, HashSet<u64>>);
impl Code {
    pub(super) fn read(contents: &Contents<'_>) -> Self {
        let links = Links::read(contents);
        let mut code = Self::default();
        for (at, symbol) in contents.symbols.iter().enumerate() {
            if symbol.place == Place::Code && format::is_named(symbol.name) {
                let hashes = code.0.entry(readable(symbol.name)).or_default();
                hashes.insert(links.content(contents, at, 0));
            }
        }
        code
    }
    pub(super) fn merge(&mut self, other: Self) {
        for (name, hashes) in other.0 {
            self.0.entry(name).or_default().extend(hashes);
        }
    }
    /// Functions in both whose code is another one in `new`.
    pub(super) fn changed<'a>(&self, new: &'a Self) -> HashSet<&'a str> {
        let new = new.0.iter();
        new.filter(|(name, new)| self.0.get(*name).is_some_and(|old| !new.is_subset(old)))
            .map(|(name, _)| &**name)
            .collect()
    }
}

/// Offset, kind, symbol, and what is added to its address.
type Link = (u64, u8, usize, i64);
/// What each symbol refers to, by section and address.
struct Links(HashMap<(usize, u64), Vec<Link>>);
impl Links {
    fn read(contents: &Contents<'_>) -> Self {
        let mut starts: Vec<_> = contents
            .symbols
            .iter()
            .filter(|symbol| symbol.section != 0)
            .map(|symbol| (symbol.section, symbol.address))
            .collect();
        starts.sort_unstable();
        starts.dedup();
        let mut links: HashMap<_, Vec<_>> = HashMap::new();
        for (section, target, info) in contents.links() {
            let address = info.address;
            let at = starts.partition_point(|start| *start <= (section, address));
            if let Some(start) = at.checked_sub(1).map(|at| starts[at])
                && start.0 == section
            {
                let links = links.entry(start).or_default();
                links.push((address - start.1, info.kind, target, info.addend));
            }
        }
        links.values_mut().for_each(|links| links.sort_unstable());
        Self(links)
    }
    fn of(&self, contents: &Contents<'_>, symbol: usize) -> &[Link] {
        let symbol = &contents.symbols[symbol];
        let links = self.0.get(&(symbol.section, symbol.address));
        links.map_or(&[], Vec::as_slice)
    }
    /// A hash of the bytes of a symbol, the names that it refers to, and the constants.
    fn content(&self, contents: &Contents<'_>, symbol: usize, depth: u32) -> u64 {
        let bytes = contents.bytes_of(&contents.symbols[symbol]);
        let links = self.of(contents, symbol);
        // A `Location` for panics changes with each line that is added above it.
        if let ([(0, _, file, _)], 24) = (links, bytes.len()) {
            let file = contents.bytes_of(&contents.symbols[*file]);
            if file.strip_suffix(b"\0").unwrap_or(file).ends_with(b".rs") {
                return 0;
            }
        }
        let targets: Vec<_> = links
            .iter()
            .map(|(offset, kind, target, addend)| {
                let symbol = &contents.symbols[*target];
                let target = if format::is_named(symbol.name) {
                    hash(&readable(symbol.name))
                } else if depth < 8 && symbol.section != 0 {
                    // Constants have names without meaning.
                    self.content(contents, *target, depth + 1)
                } else {
                    0
                };
                (*offset, *kind, target, *addend)
            })
            .collect();
        hash(&(bytes, targets))
    }
}

/// Which of the `changed` functions only run while the application starts: `main` leads
/// to them, and nothing does that `subsecond` replaces.
pub(super) fn only_at_start(
    objects: &[Object],
    running: &Running,
    changed: &HashSet<&str>,
) -> Result<Vec<String>, Failure> {
    let parsed = objects.iter().map(|object| Contents::parse(&object.bytes));
    let parsed = parsed.collect::<Result<Vec<_>, Failure>>()?;
    let links: Vec<_> = parsed.iter().map(Links::read).collect();
    let mut defined: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    for (object, contents) in parsed.iter().enumerate() {
        for (at, symbol) in contents.symbols.iter().enumerate() {
            if symbol.shared && symbol.place != Place::Undefined {
                defined.entry(symbol.name).or_default().push((object, at));
            }
        }
    }
    let reach = |is_root: &dyn Fn(&str) -> bool| {
        let mut next = Vec::new();
        for (object, contents) in parsed.iter().enumerate() {
            for (at, symbol) in contents.symbols.iter().enumerate() {
                if symbol.place != Place::Undefined && is_root(symbol.name) {
                    next.push((object, at));
                }
            }
        }
        let mut seen: HashSet<_> = next.iter().copied().collect();
        while let Some((object, at)) = next.pop() {
            for (_, _, target, _) in links[object].of(&parsed[object], at) {
                let symbol = &parsed[object].symbols[*target];
                let here = [(object, *target)];
                let targets = if symbol.place == Place::Undefined {
                    defined.get(symbol.name).map_or(&[][..], Vec::as_slice)
                } else {
                    &here
                };
                next.extend(targets.iter().filter(|target| seen.insert(**target)));
            }
        }
        let symbols = seen.into_iter();
        let symbols = symbols.map(|(object, at)| &parsed[object].symbols[at]);
        symbols
            .filter(|symbol| symbol.place == Place::Code)
            .map(|symbol| readable(symbol.name))
            .collect::<HashSet<_>>()
    };
    let again = reach(&|name| is_entry(name) && running.has(name));
    let mut once: Vec<_> = reach(&|name| name == format::MAIN)
        .into_iter()
        .filter(|name| changed.contains(&**name) && !again.contains(name))
        .collect();
    // The shortest name is the function, and not a closure in it.
    once.sort_unstable_by_key(|name| (name.len(), name.clone()));
    Ok(once)
}

#[cfg(test)]
mod tests {
    use super::super::{format::tests::make, objects::tests::CALL};
    use super::*;

    const NEW: &str = "_RNvC3app3new";
    const DRAW: &str = "_RNvC3app4draw";
    const UNUSED: &str = "_RNvC3app6unused";

    /// An application whose `main` makes the state and shows a view.
    fn app(new: u32, draw: u32, unused: u32) -> Object {
        let main: &[&str] = &[NEW, CALL];
        make(
            &[
                ("main", 1, main),
                (CALL, 1, &[DRAW]),
                (NEW, new, &[]),
                (DRAW, draw, &[]),
                (UNUSED, unused, &[]),
            ],
            None,
        )
    }
    fn once(old: &Object, new: Object) -> Vec<String> {
        let code = |object: &Object| Code::read(&Contents::parse(&object.bytes).unwrap());
        let (before, after) = (code(old), code(&new));
        let changed = before.changed(&after);
        let running = Running::read(&old.bytes).unwrap();
        only_at_start(&[new], &running, &changed).unwrap()
    }
    #[test]
    fn code_that_only_runs_at_the_start_is_found() {
        let old = app(1, 1, 1);
        let none: [&str; 0] = [];
        assert_eq!(once(&old, app(1, 1, 1)), none);
        assert_eq!(once(&old, app(1, 2, 2)), none);
        assert_eq!(once(&old, app(2, 2, 1)), ["app::new"]);
    }
    #[test]
    fn copies_of_a_function_in_two_crates_count_as_one() {
        let hashes = |hashes: &[u64]| hashes.iter().copied().collect();
        let mut old = Code(HashMap::from([("a".into(), hashes(&[1]))]));
        old.merge(Code(HashMap::from([("a".into(), hashes(&[2]))])));
        let new = |value| Code(HashMap::from([("a".into(), hashes(&[value]))]));
        assert!(old.changed(&new(2)).is_empty());
        assert_eq!(old.changed(&new(3)), HashSet::from(["a"]));
    }
}
