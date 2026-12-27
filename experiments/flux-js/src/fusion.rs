//! Elide short-lived text iterators before their library calls are emitted.
//! Keep the string in the producer's local so reads and captures remain in order.
use crate::{stdlib, types::Program};
use flux_mir::{BasicBlock, Body, Constant, Local, Operand, Rvalue, StatementKind, TerminatorKind};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub enum Step {
    Forward,
    FirstChar,
    FirstByte,
    SplitCount(char),
    CachedLength,
    CachedSlice,
    TestBytes(bool),
    Bytes,
    Chars,
    Units,
    Run { back: bool, skip: u32 },
}

impl Step {
    pub fn emit(self, p: &Program, args: &[(String, flux_ty::Ty)]) -> String {
        let s = &args[0].0;
        match self {
            Self::Forward => s.clone(),
            Self::FirstChar => format!("({s}.codePointAt(0)??null)"),
            Self::FirstByte => format!("{}({s})", p.need("firstByte")),
            Self::TestBytes(until) => format!("{}({s},{},{until})", p.need("testBytes"), args[1].0),
            Self::CachedLength => format!("{}({s},textCache)", p.need("cachedLength")),
            Self::CachedSlice => format!("{}({s},{},textCache)", p.need("cachedSlice"), args[1].0),
            Self::SplitCount(c) => format!(
                "{}({s},String.fromCodePoint({}))",
                p.need("splitCount"),
                c as u32
            ),
            Self::Units => format!("{s}.length"),
            Self::Bytes => format!("{}({s})", p.need("byteLength")),
            Self::Chars => format!("{}({s})", p.need("charCount")),
            Self::Run { back, skip } => {
                format!("{}({s},{},{back},{skip})", p.need("byteRun"), args[1].0)
            }
        }
    }
}

// Recognize the single move or borrow Flux inserts between adjacent calls.
// A branch, reused cursor or user method keeps the normal iterator protocol.
fn consumer(
    p: &Program,
    body: &Body,
    once: &HashSet<Local>,
    edges: &HashMap<BasicBlock, usize>,
    block: BasicBlock,
) -> Option<(BasicBlock, String)> {
    let TerminatorKind::Call {
        dest,
        target: Some(next),
        ..
    } = &body.blocks[block].terminator.kind
    else {
        return None;
    };
    if !dest.projection.is_empty() || !once.contains(&dest.local) || edges.get(next) != Some(&1) {
        return None;
    }
    let data = &body.blocks[*next];
    let TerminatorKind::Call { func, args, .. } = &data.terminator.kind else {
        return None;
    };
    if p.hir.is_program(*func) {
        return None;
    }
    let (Operand::Move(first) | Operand::Copy(first)) = args.first()? else {
        return None;
    };
    if !first.projection.is_empty() || !once.contains(&first.local) {
        return None;
    }
    let method = stdlib::path(p, *func);
    let mut forwarded = false;
    for statement in &data.statements {
        let StatementKind::Assign(to, rhs) = &statement.kind else {
            continue;
        };
        if to != first {
            // Running a predicate during take_while is only valid if count
            // follows immediately, with no intervening effects.
            if method == "Iterator::count" {
                return None;
            }
            continue;
        }
        let from = match rhs {
            Rvalue::Use(Operand::Move(place)) => place,
            Rvalue::Ref {
                place, raw: false, ..
            } if matches!(
                method.as_str(),
                "Iterator::next" | "Iterator::any" | "Iterator::all" | "ExactSizeIterator::len"
            ) =>
            {
                place
            }
            _ => return None,
        };
        if from != dest {
            return None;
        }
        forwarded = true;
    }
    forwarded.then_some((*next, method))
}

pub fn text(
    p: &Program,
    body: &Body,
    once: &HashSet<Local>,
    edges: &HashMap<BasicBlock, usize>,
) -> HashMap<BasicBlock, Step> {
    let mut steps = HashMap::new();
    let mut measurements = HashMap::<Local, Vec<(BasicBlock, Step)>>::new();
    let next = |b| consumer(p, body, once, edges, b);
    for (block, data) in body.blocks.iter() {
        let TerminatorKind::Call { func, .. } = data.terminator.kind else {
            continue;
        };
        if p.hir.is_program(func) {
            continue;
        }
        let method = p.hir.items.functions[func].name.as_str();
        // Group byte counts and bounded slices of the same borrowed
        // string. Check the actual string at runtime too, since a local
        // may be assigned again in a loop or reached along another edge.
        if matches!(method, "len" | "index")
            && let TerminatorKind::Call { args, .. } = &data.terminator.kind
            && let Some(Operand::Copy(first) | Operand::Move(first)) = args.first()
            && first.projection.is_empty()
            && stdlib::string(p.normalize(body.locals[first.local].ty))
        {
            let step = match (stdlib::path(p, func).as_str(), args.as_slice()) {
                ("str::len", [_]) => Step::CachedLength,
                ("Index::index", [_, Operand::Copy(r) | Operand::Move(r)])
                    if matches!(
                        p.kind(p.normalize(body.place_ty(r, p.sigs))),
                        crate::types::Kind::Range("Range", _)
                    ) =>
                {
                    Step::CachedSlice
                }
                _ => continue,
            };
            // A method call normally reborrows the receiver into a fresh local.
            let receiver = data
                .statements
                .iter()
                .rev()
                .find_map(|stmt| {
                    let StatementKind::Assign(dest, value) = &stmt.kind else {
                        return None;
                    };
                    if dest != first {
                        return None;
                    }
                    Some(match value {
                        Rvalue::Ref { place, .. }
                        | Rvalue::Use(Operand::Copy(place) | Operand::Move(place)) => place.local,
                        _ => first.local,
                    })
                })
                .unwrap_or(first.local);
            measurements
                .entry(receiver)
                .or_default()
                .push((block, step));
            continue;
        }
        if !matches!(method, "bytes" | "chars" | "encode_utf16" | "split")
            || !stdlib::path(p, func).starts_with("str::")
        {
            continue;
        }
        let Some((end, op)) = next(block) else {
            continue;
        };
        let step = match (method, op.as_str()) {
            ("split", "Iterator::count") => {
                let TerminatorKind::Call { args, .. } = &data.terminator.kind else {
                    continue;
                };
                let [_, Operand::Const(Constant::Char(separator))] = args.as_slice() else {
                    continue;
                };
                Step::SplitCount(*separator)
            }
            ("bytes", "Iterator::next") => Step::FirstByte,
            ("bytes", "Iterator::any" | "Iterator::all") => Step::TestBytes(op == "Iterator::any"),
            ("chars", "Iterator::next") => Step::FirstChar,
            ("bytes", "Iterator::count" | "ExactSizeIterator::len") => Step::Bytes,
            ("chars", "Iterator::count") => Step::Chars,
            ("encode_utf16", "Iterator::count") => Step::Units,
            ("bytes", "Iterator::take_while" | "Iterator::rev" | "Iterator::skip") => {
                let back = op == "Iterator::rev";
                let skip = if op == "Iterator::skip" {
                    let TerminatorKind::Call { args, .. } = &body.blocks[end].terminator.kind
                    else {
                        continue;
                    };
                    let [_, Operand::Const(Constant::Int { bits, .. })] = args.as_slice() else {
                        continue;
                    };
                    let Ok(n) = u32::try_from(*bits) else {
                        continue;
                    };
                    n
                } else {
                    0
                };
                let run = if op != "Iterator::take_while" {
                    let Some((run, name)) = next(end) else {
                        continue;
                    };
                    if name != "Iterator::take_while" {
                        continue;
                    }
                    run
                } else {
                    end
                };
                let Some((count, name)) = next(run) else {
                    continue;
                };
                if name != "Iterator::count" {
                    continue;
                }
                steps.insert(count, Step::Forward);
                steps.insert(run, Step::Run { back, skip });
                steps.insert(block, Step::Forward);
                if end != run {
                    steps.insert(end, Step::Forward);
                }
                continue;
            }
            _ => continue,
        };
        steps.insert(block, Step::Forward);
        steps.insert(end, step);
    }
    for uses in measurements.into_values() {
        if uses.len() > 1 && uses.iter().any(|(_, s)| matches!(s, Step::CachedLength)) {
            steps.extend(uses);
        }
    }
    steps
}
