// Select the lexer from the resolved ra-ap-rustc_lexer 0.186.0 package.
use LiteralKind::*;
use TokenKind::*;
flux_items!(
    "lib.rs",
    Token,
    TokenKind,
    LiteralKind,
    Base,
    RawStrError,
    DocStyle,
    FrontmatterAllowed,
    GuardedStr,
    strip_shebang,
    validate_raw_str,
    is_ident,
    EOF_CHAR,
    tokenize,
    is_whitespace,
    is_horizontal_whitespace
);
flux_impl!("lib.rs", Token);
flux_impl!("lib.rs", Cursor);

// Use the same Unicode data as the resolved lexer, even in older browsers.
flux_unicode!(UNICODE_VERSION);
flux_unicode!(is_xid_start);
flux_unicode!(is_xid_continue);
flux_unicode!(is_emoji_char);
mod unicode_ident {
    pub(super) use super::{is_xid_continue, is_xid_start};
}
flux_items!("lib.rs", is_id_start, is_id_continue);
trait UnicodeEmoji {
    fn is_emoji_char(self) -> bool;
}
impl UnicodeEmoji for char {
    fn is_emoji_char(self) -> bool {
        is_emoji_char(self)
    }
}
flux_items!("lib.rs", is_emoji);

use std::str::Chars;
flux_items!("lib.rs", Cursor);

mod memchr {
    pub fn memchr(byte: u8, bytes: &[u8]) -> Option<usize> {
        bytes.iter().position(|&c| c == byte)
    }
}
