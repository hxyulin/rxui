flux_unicode!(PROPERTIES_VERSION);
flux_unicode!(is_emoji_char);
pub trait UnicodeEmoji {
    fn is_emoji_char(self) -> bool;
}
impl UnicodeEmoji for char {
    fn is_emoji_char(self) -> bool {
        is_emoji_char(self)
    }
}
