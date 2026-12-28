//! Web target word layout and the narrow syntax boundary for unsafe slice operations.
pub(crate) mod pointer;

use crate::types::Res;
use flux_syntax::{
    Parse, SyntaxKind,
    ast::{ArrayExpr, AstNode, BlockExpr, CallExpr, Expr, Fn, Name, PathExpr, UnaryOp},
};

// Keep the original unsafe blocks for Flux to resolve and type check.
pub fn check(parsed: &Parse) -> Res<bool> {
    let root = parsed.root();
    let mut remaining = root
        .tokens()
        .filter(|t| t.kind() == SyntaxKind::UNSAFE_KW)
        .count();
    let mut aligned = false;
    if remaining == 0 {
        return Ok(aligned);
    }
    for block in root.descendants().filter_map(BlockExpr::cast) {
        if block.unsafe_token().is_none() || block.stmts().next().is_some() {
            continue;
        }
        let mut tail = block.tail_expr();
        while let Some(Expr::ParenExpr(paren)) = tail {
            tail = paren.expr();
        }
        match tail {
            Some(Expr::MethodCallExpr(call)) => {
                let Some(name) = call.name_ref() else {
                    continue;
                };
                let Some(args) = call.arg_list() else {
                    continue;
                };
                match (name.text(), args.args().count()) {
                    ("align_to", 0) => aligned = true,
                    ("get_unchecked", 1) => {}
                    ("add", 1) if runtime_block(block) => {}
                    _ => continue,
                }
            }
            Some(Expr::PrefixExpr(expr))
                if expr.op_kind() == Some(UnaryOp::Deref) && runtime_block(block) => {}
            _ => continue,
        }
        remaining -= 1;
    }
    if remaining != 0 {
        return Err("unsafe code".into());
    }
    Ok(aligned)
}

// Constant evaluation cannot use the JavaScript cursor checks.
fn runtime_block(block: BlockExpr<'_>) -> bool {
    let offset = block.syntax().raw_range().start();
    let mut child = block.syntax();
    while let Some(node) = child.parent() {
        if let Some(f) = Fn::cast(node) {
            return f.const_token().is_none()
                && f.body().is_some_and(|body| body.syntax() == child);
        }
        if matches!(
            node.kind(),
            SyntaxKind::CONST
                | SyntaxKind::STATIC
                | SyntaxKind::CONST_ARG
                | SyntaxKind::CONST_PARAM
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::VARIANT
        ) || BlockExpr::cast(node).is_some_and(|b| b.const_token().is_some())
            || ArrayExpr::cast(node)
                .and_then(|a| a.semicolon_token())
                .is_some_and(|t| t.raw_range().end() <= offset)
        {
            return false;
        }
        child = node;
    }
    false
}

// Flux evaluates constants for its 64-bit host. The JS target uses 32-bit
// indices throughout, including constants in generic word-processing code.
// Keep source positions intact for diagnostics in the original files.
pub fn web_layout(source: &str, parsed: &Parse) -> Option<String> {
    if !source.contains("size_of") && !source.contains("MAX") {
        return None;
    }
    let shadowed: std::collections::HashSet<_> = parsed
        .root()
        .descendants()
        .filter_map(Name::cast)
        .map(|n| n.text())
        .filter(|s| matches!(*s, "core" | "std" | "usize" | "isize"))
        .collect();
    let mut result = None;
    for node in parsed.root().descendants() {
        if CallExpr::cast(node).is_none() && PathExpr::cast(node).is_none() {
            continue;
        }
        let mut tokens = node.tokens().filter(|t| !t.kind().is_trivia());
        if !tokens
            .next()
            .is_some_and(|t| matches!(t.text(), "core" | "std") && !shadowed.contains(t.text()))
        {
            continue;
        }
        if !shadowed.is_empty() && tokens.any(|t| shadowed.contains(t.text())) {
            continue;
        }
        let spelling: String = node
            .tokens()
            .filter(|t| !t.kind().is_trivia())
            .map(|t| t.text())
            .collect();
        let value = match spelling.as_str() {
            "core::mem::size_of::<usize>()"
            | "std::mem::size_of::<usize>()"
            | "core::mem::size_of::<isize>()"
            | "std::mem::size_of::<isize>()" => "4usize",
            "core::usize::MAX" | "std::usize::MAX" => "4294967295usize",
            _ => continue,
        };
        let range = node.raw_range();
        let len = node.text().len();
        result
            .get_or_insert_with(|| source.to_owned())
            .replace_range(
                range.start() as usize..range.end() as usize,
                &format!("{value:len$}"),
            );
    }
    result
}

#[cfg(test)]
mod tests {
    use crate::compile;
    use crate::tests::assert_js;

    #[test]
    fn scalar_words_keep_offset_endianness_and_tail() {
        assert_js(
            r#"
            fn words<T>(s:&[u8])->(&[u8],&[T],&[u8]) { unsafe{s.align_to::<T>()} }
            pub fn split(s:&str,a:usize,b:usize)->(usize,Vec<u32>,usize) {
                let bytes = &s.as_bytes()[a..b];
                let (head,body,tail)=words::<u32>(bytes);
                (head.len(),body.to_vec(),tail.len())
            }
            pub fn nested()->(usize,i16,usize) {
                let v=[0u8,0,1,2,0xff,0x80,9];
                let (_,bytes)=v.split_at(2);
                let (p,w,s)=words::<i16>(bytes.get(1..).unwrap());
                (p.len(),w[0],s.len())
            }
            pub fn wide()->u64 {
                let bytes = [1u8,2,3,4,5,6,7,0xff];
                words::<u64>(&bytes).1[0]
            }
            pub fn chunk_offsets()->Vec<usize> {
                let v=[1u8,2,3,4,5,6,7,8,9,10,11,12];
                let mut out=Vec::new();
                for bytes in v.chunks_exact(3) {out.push(words::<u32>(bytes).0.len());}
                out.push(words::<u32>(v.split_first().unwrap().1).0.len());
                out
            }
            pub fn layout()->usize {core::mem::size_of::< usize >() + core::usize::MAX / 0xff}
        "#,
            r#"
            const s='abcdefghijklmnop', b=Buffer.from(s);
            for(let a=0;a<=b.length;a++) for(let j=a;j<=b.length;j++){
                const start=Math.min(j,(a+3)&~3);
                const words=[];
                for(let i=start;i+4<=j;i+=4) words.push(b.readUInt32LE(i));
                assert.deepEqual(m.split(s,a,j),[start-a,words,(j-start)%4]);
            }
            assert.deepEqual(m.nested(),[1,-32513,1]);
            assert.equal(m.wide(),0xff07060504030201n);
            assert.deepEqual(m.chunk_offsets(),[0,1,2,3,3]);
            assert.equal(m.layout(),4+0x01010101);
        "#,
        );
    }

    #[test]
    fn unchecked_slice_reads_still_check_bounds_and_shift_width() {
        assert_js(
            r#"
            pub fn read(bytes:&[u8],i:usize,n:u32)->u8 {
                unsafe { bytes.get_unchecked(i) }.wrapping_shr(n)
            }
            pub fn signed(x:i16,n:u32)->i16{x.wrapping_shl(n).wrapping_shr(n)}
            pub fn high(x:u64,n:u32)->u64{x.wrapping_shr(n)}
        "#,
            r#"
            assert.equal(m.read([3,132],1,9),66);
            assert.throws(()=>m.read([3],1,0),/bounds/);
            assert.equal(m.signed(-7,17),-7);
            assert.equal(m.high(1n<<63n,127),1n);
        "#,
        );
        for code in [
            "pub fn bad(s:&mut [u8]) {unsafe {s.get_unchecked_mut(0)};}",
            "pub fn bad(s:&[u8]) {unsafe {s.get_unchecked(1..)};}",
            "pub fn bad(s:&[u8]) {unsafe {let n=0; s.get_unchecked(n)};}",
        ] {
            assert!(compile(code).is_err(), "{code}");
        }
    }

    #[test]
    fn refuses_invalid_bit_patterns_and_other_unsafe_operations() {
        for body in [
            "unsafe { s.align_to::<bool>() }",
            "unsafe { s.align_to::<char>() }",
            "unsafe { s.align_to::<&u8>() }",
            "unsafe { s.align_to_mut::<u32>() }",
            "unsafe { let _ = s.len(); s.align_to::<u16>() }",
            "unsafe { s.align_to::<u32>() }; unsafe { 0 }",
        ] {
            assert!(
                compile(&format!("pub fn read(s:&[u8]) {{ {body}; }}")).is_err(),
                "{body}"
            );
        }
        assert!(compile("pub fn f(s:&[u16]) {unsafe {s.align_to::<u32>()};}").is_err());
    }

    #[test]
    fn exact_chunks_are_double_ended_and_retain_remainder() {
        assert_js(
            r#"
        pub fn test(n:usize)->(usize,usize,u8,u8,usize) {
            let s = [1u8,2,3,4,5,6,7];
            let mut it = s.chunks_exact(n);
            let len = it.len();
            let front = it.next().map_or(0,|a|a[0]);
            let back = it.next_back().map_or(0,|a|a[0]);
            (len,it.len(),front,back,it.remainder().len())
        }"#,
            r#"
            assert.deepEqual(m.test(2),[3,1,1,5,1]);
            assert.deepEqual(m.test(8),[0,0,0,0,7]);
            assert.deepEqual(m.test(7),[1,0,1,0,0]);
            assert.throws(()=>m.test(0));
        "#,
        );
    }
}
