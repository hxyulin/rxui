//! Safe Rust that the compiler tests run both natively and as JavaScript.
//! Every public function takes a text and gives a text.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

pub fn captures(s: &str) -> String {
    let mut total = 0;
    let mut add = |n: usize| {
        total += n;
        total
    };
    add(s.len());
    let twice = add(s.chars().count());
    let by_reference = |t: &str| s.contains(t);
    let owned = s.to_string();
    let moved = move |end: &str| owned + end;
    let found = by_reference("é");
    let name = String::from("x");
    let nested = |a: u32| move |b: u32| a * 10 + b;
    format!(
        "{total} {twice} {found} {} {}{}",
        moved("!"),
        nested(4)(2),
        name
    )
}

fn apply(f: impl Fn(u32) -> u32, times: u32) -> u32 {
    (0..times).fold(1, |n, _| f(n))
}

fn boxed(step: u32) -> Box<dyn Fn(u32) -> u32> {
    Box::new(move |n| n + step)
}

fn double(n: u32) -> u32 {
    n * 2
}

const TRIPLE: fn(u32) -> u32 = |n| n * 3;

pub fn callbacks(s: &str) -> String {
    let n = s.len() as u32;
    let list: [fn(u32) -> u32; 2] = [double, TRIPLE];
    let sum: u32 = list.iter().map(|f| f(n)).sum();
    // The closure owns its copy of the counter.
    let mut count = 0;
    let mut next = move || {
        count += 1;
        count
    };
    next();
    next();
    format!(
        "{} {} {sum} {count} {}",
        apply(double, 5),
        boxed(3)(n),
        next()
    )
}

pub fn adapters(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let long = words.iter().filter(|w| w.chars().count() > 1).count();
    let lengths: Vec<usize> = words.iter().map(|w| w.len()).collect();
    let pairs: Vec<(usize, char)> = s.chars().enumerate().skip(1).step_by(2).take(3).collect();
    let back: String = s.chars().rev().filter(|c| c.is_alphanumeric()).collect();
    let flat: String = words.iter().flat_map(|w| w.chars().take(2)).collect();
    let zipped: Vec<(u32, bool)> = (1..=3).zip([true, false]).chain([(9, true)]).collect();
    let (even, odd): (Vec<usize>, Vec<usize>) = lengths.iter().partition(|n| *n % 2 == 0);
    let until: Vec<char> = s
        .chars()
        .take_while(|c| *c != ' ')
        .skip_while(|c| *c == 'a')
        .collect();
    let windows: usize = lengths.windows(2).filter(|w| w[0] < w[1]).count();
    let numbers: Vec<i32> = words.iter().filter_map(|w| w.parse().ok()).collect();
    format!(
        "{long} {lengths:?} {pairs:?} {back} {flat} {zipped:?} {even:?} {odd:?} {until:?} {windows} {numbers:?} {}",
        words.join("+")
    )
}

pub fn consumers(s: &str) -> String {
    let lengths: Vec<usize> = s.split(' ').map(str::len).collect();
    let longest = s.split(' ').max_by_key(|w| w.len());
    let shortest = s.split(' ').min_by_key(|w| w.len());
    format!(
        "{} {} {:?} {:?} {:?} {:?} {} {:?} {:?} {:?} {}",
        s.chars().any(|c| c == 'a'),
        s.chars().all(char::is_alphabetic),
        s.chars().position(|c| c == ' '),
        s.chars().find(|c| !c.is_ascii()),
        longest,
        shortest,
        lengths.iter().sum::<usize>(),
        lengths.iter().max(),
        s.chars().last(),
        s.chars().nth(2),
        lengths
            .iter()
            .fold(String::new(), |all, n| all + &n.to_string()),
    )
}

/// `any` stops at the first match and leaves the rest of the iterator.
pub fn stops_early(s: &str) -> String {
    let mut chars = s.chars();
    let any = chars.any(|c| c == 'b');
    let rest: String = chars.by_ref().take(2).collect();
    let all = chars.all(|c| c != ' ');
    format!("{any} {rest:?} {all} {:?}", chars.collect::<String>())
}

/// Adapters do nothing until something asks, then one item at a time.
pub fn evaluation_order(s: &str) -> String {
    let log = Cell::new(1_u32);
    let note = |n: u32| {
        log.set((log.get() * 10 + n) % 100_000_000);
        n
    };
    let lazy = (1..=4).map(|n| note(n)).filter(|n| note(*n + 4) % 2 == 0);
    let before = log.get();
    let first: Vec<u32> = lazy.take(1).collect();
    let after = log.replace(1);
    let either = note(1) == 2 && note(2) == 2 || note(3) == 3;
    let tuple = (note(4), note(5) + note(6));
    let default = Some(1).unwrap_or(note(7));
    let unused = Some(1).unwrap_or_else(|| note(8));
    format!(
        "{s}{before} {after} {first:?} {either} {tuple:?} {default} {unused} {}",
        log.get()
    )
}

pub fn formatting(s: &str) -> String {
    let (n, x) = (s.len() as i32 - 3, s.len() as f64 / 8.0);
    let mut out = format!("[{s:>6}|{s:<6}|{s:^6}|{s:*^7.2}|{s:.1}]");
    out += &format!("[{n:5}|{n:<5}|{n:+}|{n:05}|{n:#x}|{n:#010b}|{n:X}|{n:o}]");
    out += &format!(
        "[{x}|{x:.1}|{x:.0}|{x:8.2}|{x:+.3}|{x:08.1}|{x:?}|{:.2}]",
        2.675
    );
    out += &format!("[{:w$.p$}|{0}|{0:?}|{{}}|{:e>4}]", x, 'é', w = 9, p = 2);
    out + &format!("[{}|{:?}|{}|{:?}]", 1e21, 1e16, f64::NAN, -0.0)
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Default)]
struct Guest {
    name: String,
    seat: Option<(u8, char)>,
    tags: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Empty,
    Held(u32),
    Named { row: u8, end: bool },
}

struct Unit;

#[derive(Debug)]
struct Pair(i8, &'static str);

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            State::Empty => f.pad("empty"),
            State::Held(n) => write!(f, "held({n:03})"),
            State::Named { row, end } => write!(f, "{row}{}", if *end { "end" } else { "" }),
        }
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unit")?;
        f.write_char_twice('é')
    }
}

trait Twice {
    fn write_char_twice(&mut self, c: char) -> fmt::Result;
}

impl Twice for fmt::Formatter<'_> {
    fn write_char_twice(&mut self, c: char) -> fmt::Result {
        write!(self, "{c}{c}")
    }
}

pub fn debug_output(s: &str) -> String {
    let guest = Guest {
        name: s.into(),
        seat: Some((3, '\'')),
        tags: vec!["a\"b", "\n\u{1}"],
    };
    let states = [
        State::Empty,
        State::Held(7),
        State::Named { row: 2, end: true },
    ];
    let mut out = format!(
        "{guest:?} {guest:#?} {:?} {states:?} {:?}",
        Guest::default(),
        Pair(-1, "é")
    );
    for state in &states {
        out += &format!(" {state} {state:>8}|");
    }
    out + &format!(
        " {Unit} {:?} {:?}",
        s.parse::<u8>(),
        s.chars().next().ok_or("none")
    )
}

pub fn values(s: &str) -> String {
    let mut a = Guest {
        name: s.into(),
        seat: None,
        tags: vec![],
    };
    let b = a.clone();
    a.name.push('!');
    a.tags.push("x");
    let mut states = vec![
        State::Named { row: 1, end: false },
        State::Held(9),
        State::Empty,
        State::Held(2),
    ];
    let copy = states[1];
    if let State::Held(n) = &mut states[1] {
        *n += 1;
    }
    states.sort();
    let shared = Rc::new(a.clone());
    let same = Rc::clone(&shared);
    format!(
        "{b:?} {} {} {states:?} {copy:?} {}",
        a == b,
        a > b,
        same.name
    )
}

fn numbers(s: &str) -> Result<Vec<u32>, std::num::ParseIntError> {
    s.split(',').map(|n| n.trim().parse::<u32>()).collect()
}

fn total(s: &str) -> Result<u32, String> {
    let list = numbers(s).map_err(|e| e.to_string())?;
    let first = list.first().ok_or_else(|| String::from("empty"))?;
    if *first == 0 {
        return Err(format!("{s:?} starts with zero"));
    }
    Ok(list.iter().sum())
}

pub fn errors(s: &str) -> String {
    let option: Option<Vec<u32>> = s.chars().map(|c| c.to_digit(10)).collect();
    let float = s.parse::<f64>().map_or(-1.0, |x| x * 2.0);
    format!("{:?} {option:?} {float} {:?}", total(s), s.parse::<i8>())
}

pub fn text(s: &str) -> String {
    let mut words: Vec<String> = s.split(' ').map(String::from).collect();
    words.push("\u{ffff}".into());
    words.push("𠮷".into());
    // Rust orders by code point, JavaScript by code unit.
    words.sort();
    words.dedup();
    let indices: Vec<(usize, char)> = s.char_indices().collect();
    let half = s
        .char_indices()
        .nth(s.chars().count() / 2)
        .map_or(0, |(i, _)| i);
    format!(
        "{words:?} {indices:?} {}/{} {:?} {:?} {:?} {:?} {} {} {}",
        &s[..half],
        &s[half..],
        s.find('é'),
        s.rsplit_once(' '),
        s.strip_prefix("a"),
        s.bytes().rev().next(),
        s.to_uppercase(),
        s.replace(' ', "_"),
        s.is_char_boundary(1),
    )
}

fn bump(list: &mut [u32], extra: &mut u32) {
    for n in list.iter_mut() {
        *n += *extra;
        *extra += 1;
    }
}

pub fn places(s: &str) -> String {
    let mut grid = [[0_u32; 3]; 2];
    let old = grid;
    grid[1][2] = s.len() as u32;
    let mut extra = 1;
    bump(&mut grid[1], &mut extra);
    let mut names = vec![String::from("a"), String::from("b")];
    names[0].push_str(s);
    std::mem::swap(&mut extra, &mut grid[0][0]);
    let taken = std::mem::take(&mut names[0]);
    let last = names.last_mut().map(|n| {
        n.push('z');
        n.len()
    });
    if let Some(n) = grid[0].iter_mut().find(|n| **n == 0) {
        *n = 77;
    }
    names.insert(1, "mid".into());
    names.retain(|n| !n.is_empty());
    format!("{grid:?} {old:?} {extra} {names:?} {taken} {last:?}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    x: i32,
    y: [i32; 2],
}
#[derive(Clone, Debug)]
struct Node {
    v: i32,
    kids: Vec<Node>,
}
#[derive(Debug, Clone)]
enum Item {
    A(Point),
    B { s: String, p: Point },
    C,
}
fn swap_in(p: &mut Point, q: Point) -> Point {
    std::mem::replace(p, q)
}
fn weigh(n: &Node) -> i32 {
    n.v + n.kids.iter().map(weigh).sum::<i32>()
}
fn grow(n: &mut Node) {
    n.v += 1;
    for k in &mut n.kids {
        grow(k);
    }
    if n.v % 2 == 0 {
        n.kids.push(Node { v: 0, kids: vec![] });
    }
}
fn pick<'a>(a: &'a mut i32, b: &'a mut i32, first: bool) -> &'a mut i32 {
    if first { a } else { b }
}
fn opt(o: &mut Option<Point>) {
    if let Some(p) = o {
        p.x = 5;
        p.y[1] = 6;
    }
}

macro_rules! line {
    ($out:ident, $($part:tt)*) => {
        $out += &format!($($part)*);
        $out.push('\n');
    };
}

/// Copies, moves and mutable borrows of values that JavaScript shares.
pub fn aliasing(input: &str) -> String {
    let mut out = String::new();
    let mut a = Point { x: 1, y: [2, 3] };
    let b = a;
    a.y[0] = 9;
    line!(out, "{a:?} {b:?}");
    let arr = [a; 3];
    let mut arr2 = arr;
    arr2[1].x = 100;
    arr2[2] = arr2[1];
    arr2[2].y[0] = -1;
    line!(out, "{arr:?} {arr2:?}");
    let old = swap_in(&mut a, b);
    a.x += 1;
    line!(out, "{a:?} {b:?} {old:?}");
    let mut t = (a, 5, String::from("t"));
    t.0.x = 77;
    let u = t.clone();
    t.0.y[1] = 88;
    t.2.push('u');
    line!(out, "{t:?} {u:?} {a:?}");
    let mut n = Node {
        v: 1,
        kids: vec![Node { v: 2, kids: vec![] }, Node { v: 3, kids: vec![] }],
    };
    let m = n.clone();
    grow(&mut n);
    line!(out, "{} {} {n:?}", weigh(&n), weigh(&m));
    let (mut x, mut y) = (1, 2);
    *pick(&mut x, &mut y, false) += 10;
    *pick(&mut x, &mut y, true) += 20;
    line!(out, "{x} {y}");
    let mut o = Some(a);
    opt(&mut o);
    let mut none = None;
    opt(&mut none);
    line!(out, "{o:?} {none:?} {a:?}");
    let mut e = Item::B {
        s: "q".into(),
        p: a,
    };
    let e2 = e.clone();
    if let Item::B { s, p } = &mut e {
        s.push('!');
        p.x = -4;
    }
    line!(out, "{e:?} {e2:?}");
    e = Item::A(a);
    if let Item::A(p) = &mut e {
        *p = Point { x: 0, y: [0, 0] };
    }
    line!(out, "{e:?} {a:?} {:?}", Item::C);
    let c = Rc::new(Cell::new(3));
    let d = c.clone();
    d.set(d.get() * 2);
    let f = {
        let c = c.clone();
        move || {
            c.set(c.get() + 1);
            c.get()
        }
    };
    line!(out, "{} {} {}", f(), f(), c.get());
    let mut v = vec![vec![0; 2]; 2];
    v[0][1] = 5;
    let w = v[0].clone();
    v[1].extend_from_slice(&w);
    line!(out, "{v:?} {w:?}");
    let mut s = String::from("aé𠮷") + input;
    s.insert(1, 'z');
    let p = s.pop();
    s.insert_str(0, "<");
    s.truncate(5);
    line!(out, "{s} {p:?} {}", s.len());
    let mut fns: Vec<Box<dyn FnMut() -> i32>> = Vec::new();
    for i in 0..3 {
        let mut k = i;
        fns.push(Box::new(move || {
            k += 10;
            k
        }));
    }
    let mut calls = vec![];
    for f in &mut fns {
        calls.push(f());
        calls.push(f());
    }
    line!(out, "{calls:?}");
    let mut it = [1, 2, 3, 4, 5].iter().peekable();
    let mut g = vec![];
    while let Some(a) = it.next() {
        if let Some(b) = it.next_if(|b| **b % 2 == 0) {
            g.push((*a, *b));
        }
    }
    line!(out, "{g:?}");
    let mut log = String::new();
    {
        let mut say = |s: &str| {
            log.push_str(s);
            log.len()
        };
        let r = say("a") + say("bc") * say("d");
        line!(out, "{r}");
    }
    line!(out, "{log}");
    let mut slots = [None, Some(3), None];
    for (i, s) in slots.iter_mut().enumerate() {
        if s.is_none() {
            *s = Some(i);
        }
    }
    let taken = slots[1].take();
    let g = slots[0].get_or_insert(9);
    *g += 1;
    let z = slots[1].insert(6);
    *z += 1;
    line!(out, "{slots:?} {taken:?}");
    'a: for i in 0.. {
        for j in 0..i {
            if i * j > 20 {
                line!(out, "{i} {j}");
                break 'a;
            }
            if j == 3 {
                continue 'a;
            }
        }
    }
    let mut r = 1..=3;
    r.next();
    line!(out, "{:?}", r.next_back());
    line!(out, "{:?}", r.next());
    line!(out, "{:?}", r.next());
    line!(
        out,
        "{:?} {:?}",
        1u8.checked_sub(2),
        i32::MAX.wrapping_add(1)
    );
    line!(out, "{} {} {}", -7 / 2, -7 % 3, (-7i64 / 2) as i8);
    line!(
        out,
        "{} {} {} {}",
        300i32 as u8,
        -1i32 as u64,
        3.99f64 as i32,
        f64::NAN as i32
    );
    line!(out, "{} {} {}", 1e10 as i32, -5.5f64 as u8, u64::MAX as f64);
    line!(out, "{:?} {:?}", 0.1 + 0.2, 1.0 / 3.0);
    line!(out, "{:?}", "a,b,,c".splitn(3, ',').collect::<Vec<_>>());
    line!(out, "{:?}", "  x y ".split(' ').collect::<Vec<_>>());
    line!(out, "{:?}", "l1\r\nl2\n\nl3\n".lines().collect::<Vec<_>>());
    line!(
        out,
        "{:?}",
        (1..4)
            .flat_map(|i| (0..i).map(move |j| i * j))
            .collect::<Vec<_>>()
    );
    line!(
        out,
        "{:?}",
        ["b", "a"]
            .iter()
            .zip(1..)
            .map(|(s, n)| format!("{s}{n}"))
            .collect::<Vec<_>>()
            .concat()
    );
    out
}

trait Shape {
    fn area(&self) -> f64;
    fn label(&self) -> String {
        format!("{:.1}", self.area())
    }
}

struct Square(f64);

struct Strip {
    long: f64,
}

impl Shape for Square {
    fn area(&self) -> f64 {
        self.0 * self.0
    }
}

impl Shape for Strip {
    fn area(&self) -> f64 {
        self.long
    }
    fn label(&self) -> String {
        "strip".into()
    }
}

fn largest<T: PartialOrd + Copy>(list: &[T]) -> Option<T> {
    let mut list = list.iter().copied();
    let first = list.next()?;
    Some(list.fold(first, |a, b| if b > a { b } else { a }))
}

fn describe(shape: &impl Shape) -> String {
    shape.label() + "/" + &shape.area().to_string()
}

struct Countdown(u32);

impl Iterator for Countdown {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        self.0 = self.0.checked_sub(1)?;
        Some(self.0)
    }
}

pub fn generics(s: &str) -> String {
    let n = s.len() as f64;
    let labels = [describe(&Square(n)), describe(&Strip { long: 2.5 })];
    let down: Vec<u32> = Countdown(4).filter(|n| n % 2 == 1).collect();
    let chars: Vec<char> = s.chars().collect();
    format!(
        "{labels:?} {down:?} {:?} {:?} {:?}",
        largest(&chars),
        largest(&[1.5, 0.5]),
        largest::<u8>(&[])
    )
}

pub fn integers(s: &str) -> String {
    let n = s.len() as u32;
    let big = u64::MAX - u64::from(n);
    let search = [1, 3, 3, 3, 5, 8];
    format!(
        "{big} {} {} {:?} {:?} {:?} {} {} {:?} {:?} {}",
        big / 3,
        i64::MIN + i64::from(n),
        n.checked_sub(3),
        250_u8.checked_add(n as u8),
        200_u8.wrapping_add(100),
        (n as u8).saturating_sub(4),
        (-7_i32).rem_euclid(n as i32 + 1),
        search.binary_search(&n),
        search.binary_search_by_key(&(n * 2), |x| x * 2),
        search.partition_point(|x| *x < n) as u32 + n.rotate_left(n + 30) % 1000,
    )
}

/// Each of these texts stops the program in its own way.
pub fn panics(s: &str) -> String {
    let list = [1, 2, 3];
    match s {
        "index" => list[s.len()].to_string(),
        "slice" => "aé"[..2].into(),
        "unwrap" => s.parse::<u8>().unwrap().to_string(),
        "expect" => list.iter().find(|n| **n == 9).expect("nine").to_string(),
        "divide" => (7 / (s.len() - 6)).to_string(),
        "assert" => {
            assert_eq!(list.len(), s.len(), "for {s}");
            String::new()
        }
        "custom" => panic!("stopped at {s:?} {:>4}", list[0]),
        _ => unreachable!("{s}"),
    }
}
