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
flux_methods!("lib.rs", Token, new);
flux_methods!(
    "lib.rs",
    Cursor,
    guarded_double_quoted_string,
    advance_token,
    frontmatter,
    eat_while,
    line_comment,
    block_comment,
    whitespace,
    ident_or_unknown_prefix,
    invalid_ident,
    c_or_byte_string,
    number,
    lifetime_or_char,
    single_quoted_string,
    double_quoted_string,
    raw_double_quoted_string,
    raw_string_unvalidated,
    eat_decimal_digits,
    eat_hexadecimal_digits,
    eat_float_exponent,
    eat_literal_suffix,
    eat_identifier
);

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

// Use a borrowed suffix in place of the library iterator. Every peek is a
// value copy, and advancing a token never scans the rest of the document.
#[flux_field(chars, Chars<'a> => Window<'a>)]
flux_items!("lib.rs", Cursor);
flux_methods!("lib.rs", Cursor, as_str, is_eof, second, third, bump);

#[derive(Clone)]
struct Window<'a> {
    remaining: &'a str,
    previous: char,
    offset: usize,
}
impl<'a> Window<'a> {
    fn as_str(&self) -> &'a str {
        self.remaining
    }
    fn next(&mut self) -> Option<char> {
        let c = self.remaining.chars().next()?;
        self.advance(c.len_utf8());
        self.previous = c;
        Some(c)
    }
    fn advance(&mut self, n: usize) {
        self.remaining = &self.remaining[n..];
        self.offset += n;
    }
}
#[flux_replace("lib.rs")]
impl<'a> Cursor<'a> {
    // Use the byte position at token start in place of a remaining-length
    // count. Their differences give the same result without a suffix scan.
    pub fn new(input: &'a str, frontmatter_allowed: FrontmatterAllowed) -> Cursor<'a> {
        Cursor {
            len_remaining: 0,
            chars: Window {
                remaining: input,
                previous: EOF_CHAR,
                offset: 0,
            },
            frontmatter_allowed,
        }
    }
    // A one-character peek is common enough to avoid copying a window.
    pub fn first(&self) -> char {
        self.as_str().chars().next().unwrap_or(EOF_CHAR)
    }
    pub(crate) fn prev(&self) -> char {
        self.chars.previous
    }
    pub(crate) fn pos_within_token(&self) -> u32 {
        (self.chars.offset - self.len_remaining) as u32
    }
    pub(crate) fn reset_pos_within_token(&mut self) {
        self.len_remaining = self.chars.offset;
    }
    pub(crate) fn bump_bytes(&mut self, n: usize) {
        self.chars.advance(n);
    }
    pub(crate) fn eat_until(&mut self, byte: u8) {
        let n = self
            .as_str()
            .find(byte as char)
            .unwrap_or_else(|| self.as_str().len());
        self.bump_bytes(n);
    }
}
