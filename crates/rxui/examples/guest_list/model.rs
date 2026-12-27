//! State and actions shared by the native, WebDom and JavaScript builds.
pub struct Guests {
    email: String,
    confirmation: String,
    guests: Vec<String>,
    show_all: bool,
}

pub fn start() -> Guests {
    Guests {
        email: String::new(),
        confirmation: String::new(),
        guests: Vec::new(),
        show_all: false,
    }
}

pub fn email(s: &Guests) -> String {
    s.email.clone()
}

pub fn confirmation(s: &Guests) -> String {
    s.confirmation.clone()
}

pub fn edit_email(s: &mut Guests, value: String) {
    s.email = value;
}

pub fn edit_confirmation(s: &mut Guests, value: String) {
    s.confirmation = value;
}

pub fn email_error(s: &Guests) -> Option<&'static str> {
    if s.email.is_empty() {
        return None;
    }
    if s.guests.contains(&s.email) {
        return Some("Already on the guest list");
    }
    for c in s.email.chars() {
        if c.is_whitespace() || c.is_ascii_control() {
            return Some("Remove spaces and control characters");
        }
    }
    match s.email.split_once('@') {
        Some((name, host))
            if !name.is_empty()
                && host.contains('.')
                && !host.contains('@')
                && !host.starts_with('.')
                && !host.ends_with('.') =>
        {
            None
        }
        _ => Some("Enter an address such as ada@example.org"),
    }
}

pub fn confirmation_error(s: &Guests) -> Option<&'static str> {
    (!s.confirmation.is_empty() && s.confirmation != s.email).then_some("The addresses differ")
}

pub fn blocked(s: &Guests) -> bool {
    s.email.is_empty()
        || s.confirmation.is_empty()
        || email_error(s).is_some()
        || confirmation_error(s).is_some()
}

pub fn add(s: &mut Guests) {
    if !blocked(s) {
        s.guests.push(s.email.clone());
        s.email.clear();
        s.confirmation.clear();
    }
}

pub fn has_guests(s: &Guests) -> bool {
    !s.guests.is_empty()
}

pub fn undo(s: &mut Guests) {
    if let Some(last) = s.guests.pop() {
        s.email = last;
        s.confirmation.clear();
    }
}

pub fn reset(s: &mut Guests) {
    *s = start();
}

pub fn summary(s: &Guests) -> String {
    let mut text = s.guests.len().to_string();
    text.push_str(if s.guests.len() == 1 {
        " guest"
    } else {
        " guests"
    });
    text
}

pub fn show_all(s: &Guests) -> bool {
    s.show_all
}

pub fn set_show_all(s: &mut Guests, value: bool) {
    s.show_all = value;
}

pub fn details(s: &Guests) -> String {
    if s.show_all {
        let mut list = String::new();
        for guest in &s.guests {
            if !list.is_empty() {
                list.push('\n');
            }
            list.push_str(guest);
        }
        return list;
    }
    let mut text = String::from("Last added  ·  ");
    text.push_str(&s.guests.last().cloned().unwrap_or(String::new()));
    text
}
