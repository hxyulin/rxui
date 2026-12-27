// A model for moving a caret in a text field. Lengths and positions must
// use the same units. The caller decides what a step represents.
fn clamp(position: u32, length: u32) -> u32 {
    if position > length { length } else { position }
}

pub fn advance(position: u32, length: u32, forward: bool) -> u32 {
    let position = clamp(position, length);
    if forward && position < length {
        position + 1
    } else if !forward && position > 0 {
        position - 1
    } else {
        position
    }
}
