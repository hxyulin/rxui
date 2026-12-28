//! Elide short-lived text iterators before their library calls are emitted.
//! Keep the string in the producer's local so reads and captures remain in order.
use crate::{stdlib, types::Program};
use flux_mir::{BasicBlock, Body, Constant, Local, Operand, Rvalue, StatementKind, TerminatorKind};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub enum Step {
    Forward,
    WordCursor,
    NextWord,
    NextGroup(usize, Local),
    Tail(usize),
    FirstChar,
    RemainingBytes,
    FirstByte,
    SplitCount(char),
    CachedLength { with_bytes: bool },
    CachedSlice,
    CachedBytes,
    CachedSuffix,
    PassCache,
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
            Self::PassCache => unreachable!("handled by direct call emission"),
            Self::CachedBytes => format!("{}({s},textCache)", p.need("cachedBytes")),
            Self::CachedSuffix => format!(
                "{}({s},{}.start,textCache)",
                p.need("cachedSuffix"),
                args[1].0
            ),
            Self::RemainingBytes => format!("{s}.remainingBytes()"),
            Self::WordCursor => format!("({{v:{s},i:0}})"),
            Self::NextWord => format!("({s}.i<{s}.v.length?{s}.v[{s}.i++]:null)"),
            Self::NextGroup(n, _) => format!("({s}.i+{n}<={s}.v.length?({s}.i+={n},{s}):null)"),
            Self::Tail(n) => format!("{}({s},{n})", p.need("chunkTail")),
            Self::Forward => s.clone(),
            Self::FirstChar => format!("({s}.codePointAt(0)??null)"),
            Self::FirstByte => format!("{}({s})", p.need("firstByte")),
            Self::TestBytes(until) => format!("{}({s},{},{until})", p.need("testBytes"), args[1].0),
            Self::CachedLength { with_bytes } => {
                let helper = if with_bytes {
                    "windowLength"
                } else {
                    "cachedLength"
                };
                format!("{}({s},textCache)", p.need(helper))
            }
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
    if matches!(method.as_str(), "str::len" | "IntoIterator::into_iter")
        && first == dest
        && data.statements.is_empty()
    {
        return Some((*next, method));
    }
    let mut forwarded = false;
    for statement in &data.statements {
        let StatementKind::Assign(to, rhs) = &statement.kind else {
            continue;
        };
        if to != first {
            // Running a predicate during take_while is only valid if count
            // follows immediately, with no intervening effects.
            if matches!(method.as_str(), "Iterator::count" | "str::len") {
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
                "Iterator::next"
                    | "Iterator::any"
                    | "Iterator::all"
                    | "ExactSizeIterator::len"
                    | "str::len"
                    | "ChunksExact::remainder"
            ) =>
            {
                place
            }
            _ => return None,
        };
        let reborrow = method == "str::len"
            && from.local == dest.local
            && matches!(&*from.projection, [flux_mir::ProjectionElem::Deref]);
        if from != dest && !reborrow {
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
    let mut forward = Vec::new();
    let next = |b| consumer(p, body, once, edges, b);
    for (block, data) in body.blocks.iter() {
        let TerminatorKind::Call {
            func,
            ref args,
            ref dest,
            ..
        } = data.terminator.kind
        else {
            continue;
        };
        if p.hir.is_program(func) {
            // A borrowed string returned alongside a result can be the
            // unconsumed suffix. Share the caller's last-value cache on
            // direct calls only. The runtime checks the actual value.
            let ret = p.normalize(body.place_ty(dest, p.sigs));
            if (stdlib::string(ret)
                || (p.align && ret == flux_ty::Ty::int(flux_ty::IntTy::Usize) && args.len()==1)
                || matches!(p.kind(ret), crate::types::Kind::Tuple(ts) if ts.iter().any(|&t| stdlib::string(t))))
                && args.iter().any(|a| matches!(a, Operand::Copy(r) | Operand::Move(r) if stdlib::string(p.normalize(body.place_ty(r, p.sigs)))))
                && p.hir.items.functions[func].ctor.is_none()
            {
                forward.push(block);
            }
            continue;
        }
        let method = p.hir.items.functions[func].name.as_str();
        // Index non-escaping word groups directly in the source slice.
        if p.align
            && matches!(method, "iter" | "chunks_exact" | "into_iter")
            && let Some(Operand::Copy(src) | Operand::Move(src)) = args.first()
            && let crate::types::Kind::Ref(flux_ty::Mutability::Not, t) =
                p.kind(p.normalize(body.place_ty(src, p.sigs)))
            && let flux_ty::TyKind::Slice(elem) = t.kind()
            && let Some(int) = elem.as_int()
        {
            let path = stdlib::path(p, func);
            let width = match (path.as_str(), args.as_slice()) {
                ("slice::iter" | "IntoIterator::into_iter", [_]) => 0,
                (
                    "slice::chunks_exact",
                    [
                        _,
                        Operand::Const(Constant::Int {
                            bits: n @ 1..=4_294_967_295,
                            ..
                        }),
                    ],
                ) if crate::types::width(int) >= 16 => *n as usize,
                _ => continue,
            };
            let cursor = if path == "IntoIterator::into_iter" {
                dest
            } else if let Some((end, op)) = next(block) {
                if width != 0 && op == "ChunksExact::remainder" {
                    steps.insert(block, Step::Forward);
                    steps.insert(end, Step::Tail(width));
                    continue;
                }
                if op != "IntoIterator::into_iter" {
                    continue;
                }
                let TerminatorKind::Call { dest, .. } = &body.blocks[end].terminator.kind else {
                    continue;
                };
                dest
            } else {
                continue;
            };
            if cursor.projection.is_empty()
                && let Some(step) = crate::words::next(p, body, once, cursor.local)
            {
                let op = if width == 0 {
                    Step::NextWord
                } else if let Some(group) = crate::words::indexed_group(body, step) {
                    Step::NextGroup(width, group)
                } else {
                    continue;
                };
                steps.insert(block, Step::WordCursor);
                steps.insert(step, op);
            }
            continue;
        }
        // Group byte counts and bounded slices of the same borrowed
        // string. Check the actual string at runtime too, since a local
        // may be assigned again in a loop or reached along another edge.
        if matches!(method, "len" | "index" | "as_bytes")
            && let TerminatorKind::Call { args, .. } = &data.terminator.kind
            && let Some(Operand::Copy(first) | Operand::Move(first)) = args.first()
            && first.projection.is_empty()
            && stdlib::string(p.normalize(body.locals[first.local].ty))
        {
            let step = match (stdlib::path(p, func).as_str(), args.as_slice()) {
                ("str::len", [_]) => Step::CachedLength { with_bytes: false },
                ("str::as_bytes", [_]) => Step::CachedBytes,
                ("Index::index", [_, Operand::Copy(r) | Operand::Move(r)])
                    if matches!(
                        p.kind(p.normalize(body.place_ty(r, p.sigs))),
                        crate::types::Kind::Range("RangeFrom", _)
                    ) =>
                {
                    Step::CachedSuffix
                }
                ("Index::index", [_, Operand::Copy(r) | Operand::Move(r)])
                    if matches!(
                        p.kind(p.normalize(body.place_ty(r, p.sigs))),
                        crate::types::Kind::Range("Range" | "RangeTo", _)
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
        if method == "as_str"
            && stdlib::path(p, func) == "Chars::as_str"
            && let Some((end, op)) = next(block)
            && op == "str::len"
        {
            steps.insert(block, Step::Forward);
            steps.insert(end, Step::RemainingBytes);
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
    // Several scalar measurements of one string can share its encoded bytes.
    // Only calls proven pure by the measurement pass can skip execution.
    let scalar = p.align
        && body.param_count == 1
        && p.normalize(body.locals[Body::RETURN].ty) == flux_ty::Ty::int(flux_ty::IntTy::Usize)
        && body
            .params()
            .any(|arg| stdlib::string(p.normalize(body.locals[arg].ty)));
    for mut uses in measurements.into_values() {
        // A fused Chars::as_str().len() consumes the cursor itself. Do
        // not give that call the string cache used by a different slice.
        uses.retain(|(block, _)| !steps.contains_key(block));
        if scalar {
            steps.extend(
                uses.iter()
                    .copied()
                    .filter(|(_, s)| matches!(s, Step::CachedBytes)),
            );
        }
        let window = uses.iter().any(|(_, s)| matches!(s, Step::CachedSuffix))
            && uses.iter().any(|(_, s)| matches!(s, Step::CachedBytes));
        if window {
            for (_, step) in &mut uses {
                if let Step::CachedLength { with_bytes } = step {
                    *with_bytes = true;
                }
            }
        } else {
            uses.retain(|(_, s)| !matches!(s, Step::CachedSuffix | Step::CachedBytes));
        }
        if (uses.len() > 1 || !forward.is_empty())
            && uses
                .iter()
                .any(|(_, s)| matches!(s, Step::CachedLength { .. }))
        {
            steps.extend(uses);
        }
    }
    if steps
        .values()
        .any(|s| matches!(s, Step::CachedLength { .. }))
    {
        steps.extend(forward.into_iter().map(|b| (b, Step::PassCache)));
    }
    steps
}
