//! Structure the remaining joins after single-entry blocks have been inlined.
//! Jump offsets are recorded during emission, never inferred from JS text.
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
};

pub struct Jump {
    pub at: usize,
    pub target: usize,
}

pub struct Chunk {
    pub code: String,
    pub jumps: Vec<Jump>,
}

impl Chunk {
    fn emit(&self, js: &mut String, mut branch: impl FnMut(&mut String, &Jump)) {
        let mut from = 0;
        for jump in &self.jumps {
            js.push_str(&self.code[from..jump.at]);
            branch(js, jump);
            from = jump.at;
        }
        js.push_str(&self.code[from..]);
    }
}

type Graph = BTreeMap<usize, Chunk>;

pub fn emit(js: &mut String, graph: &Graph, start: usize) {
    if graph[&start].jumps.is_empty() {
        js.push_str(&graph[&start].code);
        return;
    }
    if let Some(layout) = Layout::new(graph, start) {
        layout.emit(js, graph);
        return;
    }
    writeln!(js, "let pc={start};for(;;)switch(pc){{").unwrap();
    for (id, chunk) in graph {
        write!(js, "case {id}:").unwrap();
        chunk.emit(js, |js, jump| {
            writeln!(js, "pc={};continue;", jump.target).unwrap()
        });
    }
    js.push_str("}\n");
}

enum Scope {
    Block(usize),
    Loop(usize),
}

struct Layout {
    order: Vec<usize>,
    index: BTreeMap<usize, usize>,
    open: Vec<Vec<Scope>>,
    // Where execution goes at the end of each chunk without an explicit jump.
    next: Vec<usize>,
}

impl Layout {
    fn new(graph: &Graph, start: usize) -> Option<Self> {
        // Bound both the quadratic scope pass and nesting in the JS parser.
        let n = graph.len();
        if n > 256 {
            return None;
        }
        fn visit(graph: &Graph, id: usize, seen: &mut HashSet<usize>, order: &mut Vec<usize>) {
            if seen.insert(id) {
                for jump in &graph[&id].jumps {
                    visit(graph, jump.target, seen, order);
                }
                order.push(id);
            }
        }
        let mut order = Vec::new();
        visit(graph, start, &mut HashSet::new(), &mut order);
        order.reverse();
        let index: BTreeMap<_, _> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let mut loops = vec![0; n];
        let mut first = vec![n; n + 1];
        for (i, id) in order.iter().enumerate() {
            for jump in &graph[id].jumps {
                let j = index[&jump.target];
                if j <= i {
                    loops[j] = i + 1;
                } else {
                    first[j] = first[j].min(i);
                }
            }
        }
        // Contain nested loops in their entirety. Entering the middle of a
        // loop cannot be expressed by a structured branch. Keep the switch.
        for head in (0..n).rev() {
            let mut i = head + 1;
            while i < loops[head] {
                if first[i] < head {
                    return None;
                }
                loops[head] = loops[head].max(loops[i]);
                i += 1;
            }
        }
        // The innermost loop closing at this boundary restarts before
        // execution reaches the next chunk.
        let mut next: Vec<_> = (1..=n).collect();
        for (head, &end) in loops.iter().enumerate() {
            if end != 0 {
                next[end - 1] = head;
            }
        }
        let mut open: Vec<Vec<Scope>> = (0..n).map(|_| Vec::new()).collect();
        let mut scopes = Vec::new();
        for (end, &earliest) in first.iter().enumerate().skip(1) {
            // Work from the inside out for scopes with the same end.
            for head in (0..end).rev() {
                if loops[head] == end {
                    open[head].push(Scope::Loop(end));
                    scopes.push((head, end));
                }
            }
            if earliest == n {
                continue;
            }
            let mut start = earliest;
            if start + 1 == end && next[start] == end {
                let chunk = &graph[&order[start]];
                if !chunk
                    .jumps
                    .iter()
                    .any(|jump| jump.at < chunk.code.len() && index[&jump.target] == end)
                {
                    continue;
                }
            }
            // A break must enclose all earlier scopes crossing its start.
            // Moving the start outwards preserves single-entry loop bodies.
            for &(a, b) in scopes.iter().rev() {
                if a < start && start < b {
                    start = a;
                }
            }
            open[start].push(Scope::Block(end));
            scopes.push((start, end));
        }
        Some(Self {
            order,
            index,
            open,
            next,
        })
    }

    fn emit(&self, js: &mut String, graph: &Graph) {
        let mut close = vec![0; self.order.len() + 1];
        for (i, id) in self.order.iter().enumerate() {
            for scope in self.open[i].iter().rev() {
                match *scope {
                    Scope::Block(end) => {
                        writeln!(js, "b{end}:{{").unwrap();
                        close[end] += 1;
                    }
                    Scope::Loop(end) => {
                        writeln!(js, "l{i}:for(;;){{").unwrap();
                        close[end] += 1;
                    }
                }
            }
            let chunk = &graph[id];
            chunk.emit(js, |js, jump| {
                let j = self.index[&jump.target];
                if jump.at == chunk.code.len() && self.next[i] == j {
                    return;
                }
                if j <= i {
                    writeln!(js, "continue l{j};").unwrap();
                } else {
                    writeln!(js, "break b{j};").unwrap();
                }
            });
            for _ in 0..close[i + 1] {
                js.push_str("}\n");
            }
        }
    }
}
