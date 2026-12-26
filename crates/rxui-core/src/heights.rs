//! Heights of the rows of a list, when they differ.
use crate::{each::Each, style::Size, theme, tree::Tree};
use std::{collections::HashMap, fmt, ops::Range, rc::Rc};

/// Computes the height of a row from its data.
pub(crate) type HeightOf<T> = Rc<dyn Fn(&T) -> Size>;
pub(crate) enum Height<T> {
    One(Size),
    By(HeightOf<T>),
    Measured(Size),
}
/// The height of the rows of [`Ui::list`](crate::Ui::list). A number, or a name such as
/// [`theme::ROW_HEIGHT`](crate::theme::ROW_HEIGHT), is the height of all rows. It is the fastest: a
/// list with 100,000 rows then needs no memory for them.
///
/// The others need 4 to 8 bytes for each row of the list.
pub struct RowHeight<T>(pub(crate) Height<T>);
impl<T> fmt::Debug for RowHeight<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Height::One(height) => write!(f, "RowHeight({height:?})"),
            Height::By(_) => f.write_str("RowHeight::by"),
            Height::Measured(guess) => write!(f, "RowHeight::measured({guess:?})"),
        }
    }
}
impl<T> From<f32> for RowHeight<T> {
    /// # Panics
    /// If the height is not a positive number.
    #[track_caller]
    fn from(height: f32) -> Self {
        Size::new(height).into()
    }
}
impl<T> From<Size> for RowHeight<T> {
    /// # Panics
    /// If the height is not a positive number.
    #[track_caller]
    fn from(height: Size) -> Self {
        assert!(
            height.number().is_some() || is_height(height.0),
            "the height of a row is positive, not {height:?}"
        );
        Self(Height::One(height))
    }
}
impl<T> RowHeight<T> {
    /// Computes the height of a row from its data, for example a header among normal rows.
    ///
    /// `f` returns a number or a name such as [`theme::ROW_HEIGHT`](crate::theme::ROW_HEIGHT). It runs
    /// once for each row of the list, and again when [`ListValue::set_at`] or [`ListValue::replace`]
    /// gives a row other data. After another [`Density`](crate::Density), or another theme with other
    /// sizes, it runs for all rows. Sources that it reads are not followed. The compiler needs the type
    /// of the row: `RowHeight::by(|hit: &Hit| hit.height())`.
    ///
    /// The list panics if a height is not a positive number.
    ///
    /// [`ListValue::set_at`]: crate::ListValue::set_at
    /// [`ListValue::replace`]: crate::ListValue::replace
    pub fn by<H: Into<Size>>(f: impl Fn(&T) -> H + 'static) -> Self {
        Self(Height::By(Rc::new(move |row| f(row).into())))
    }
    /// Each row is as high as its content. Until a row was visible once, the list counts it with
    /// `guess`: logical pixels, or a name such as [`theme::ROW_HEIGHT`](crate::theme::ROW_HEIGHT). So
    /// the thumb of the scroll bar can change its length a little while the user scrolls. The first
    /// visible row stays at its place.
    ///
    /// If the guess is a name, the rows that are not visible grow and shrink with it when the density
    /// changes.
    ///
    /// # Panics
    /// If the guess is not a positive number.
    #[track_caller]
    pub fn measured(guess: impl Into<Size>) -> Self {
        let guess = guess.into();
        assert!(
            guess.number().is_some() || is_height(guess.0),
            "the height of a row is positive, not {guess:?}"
        );
        Self(Height::Measured(guess))
    }
    /// What a list counts before it knows more.
    pub(crate) fn guess(&self) -> Size {
        match self.0 {
            Height::One(height) => height,
            Height::Measured(height) => height,
            // Accessibility actions scroll by a line, which this replaces.
            Height::By(_) => Size::new(1.),
        }
    }
}
fn is_height(height: f32) -> bool {
    height > 0. && height.is_finite()
}
/// The number of a height in the current density.
///
/// # Panics
/// If it is no height.
pub(crate) fn pixels(height: Size) -> f32 {
    let height = theme::sizes(|sizes, _| height.resolve(sizes));
    assert!(
        is_height(height),
        "the height of a row is positive, not {height}"
    );
    height
}

/// A block has at most this many rows. An insertion moves the rows of one block.
const MOST: usize = 512;
#[derive(Default)]
struct Block {
    sum: f64,
    heights: Vec<f32>,
    /// [`RowId::slot`](crate::list::RowId::slot) of each row, to find its height again after a sort. Another row can have
    /// the slot by then, and starts with a bad guess. Empty if heights are not measured.
    slots: Vec<u32>,
}
/// The heights of all rows of a list, in order.
#[derive(Default)]
pub(crate) struct Heights {
    blocks: Vec<Block>,
    len: usize,
    /// What rows count that were not measured yet. Zero if none are.
    pub guess: f32,
}
impl Heights {
    /// Follows another guess with all rows.
    pub fn scale_to(&mut self, guess: f32) {
        let by = guess / std::mem::replace(&mut self.guess, guess);
        for block in &mut self.blocks {
            block.heights.iter_mut().for_each(|height| *height *= by);
            block.sum = block.heights.iter().copied().map(f64::from).sum();
        }
    }
    /// Without `slots`, the slots are left out.
    pub fn new(rows: impl IntoIterator<Item = (f32, Option<u32>)>) -> Self {
        let mut all = Self::default();
        for (height, slot) in rows {
            // Room for insertions.
            if (all.blocks.last()).is_none_or(|b| b.heights.len() >= MOST * 3 / 4) {
                all.blocks.push(Block {
                    heights: Vec::with_capacity(MOST * 3 / 4),
                    slots: Vec::with_capacity(if slot.is_some() { MOST * 3 / 4 } else { 0 }),
                    ..Block::default()
                });
            }
            let block = all.blocks.last_mut().expect("there is one");
            block.sum += f64::from(height);
            block.heights.push(height);
            block.slots.extend(slot);
            all.len += 1;
        }
        all
    }
    /// Heights for the rows with these slots. They keep those of `old`, and others get `guess`.
    pub fn follow(old: Option<Box<Self>>, slots: &[u32], guess: f32) -> Box<Self> {
        let mut heights = match old {
            Some(mut old) => {
                if old.splice(slots, guess) {
                    return old;
                }
                let known = old.by_slot();
                let height = |slot| known.get(slot).copied().unwrap_or(guess);
                Self::new(slots.iter().map(|slot| (height(slot), Some(*slot))))
            }
            None => Self::new(slots.iter().map(|slot| (guess, Some(*slot)))),
        };
        heights.guess = guess;
        Box::new(heights)
    }
    /// Brings the slots to `slots`, if only one run of rows differs and it is short. New rows get
    /// the height `guess`. Returns false if it changed nothing.
    pub fn splice(&mut self, slots: &[u32], guess: f32) -> bool {
        let len = slots.len();
        // Most blocks are the same, and comparing a whole one is much faster than its rows.
        let (mut first, mut last) = (0, 0);
        for block in &self.blocks {
            let new = &slots[first..];
            if new.starts_with(&block.slots) {
                first += block.slots.len();
                continue;
            }
            let pairs = block.slots.iter().zip(new);
            first += pairs.take_while(|(old, new)| old == new).count();
            break;
        }
        for block in self.blocks.iter().rev() {
            // A row counts once, at the start or at the end.
            let most = self.len().min(len) - first - last;
            let old = &block.slots[block.slots.len().saturating_sub(most)..];
            let new = &slots[..len - last];
            if new.ends_with(old) {
                last += old.len();
                continue;
            }
            let pairs = old.iter().rev().zip(new.iter().rev());
            last += pairs.take_while(|(old, new)| old == new).count();
            break;
        }
        let (gone, new) = (self.len() - first - last, len - first - last);
        // Making all blocks again costs about as much.
        if gone + new > len / 16 + 32 {
            return false;
        }
        for _ in 0..gone {
            self.remove(first);
        }
        for (at, slot) in slots.iter().enumerate().skip(first).take(new) {
            self.insert(at, guess, Some(*slot));
        }
        true
    }
    /// The heights by [`RowId::slot`](crate::list::RowId::slot).
    pub fn by_slot(&self) -> HashMap<u32, f32, rustc_hash::FxBuildHasher> {
        let blocks = self.blocks.iter();
        blocks
            .flat_map(|b| b.slots.iter().copied().zip(b.heights.iter().copied()))
            .collect()
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn total(&self) -> f64 {
        self.blocks.iter().map(|b| b.sum).sum()
    }
    /// The block of a row, the place in it, and the sum of all blocks before.
    fn find(&self, mut at: usize) -> Option<(usize, usize, f64)> {
        let mut top = 0.;
        for (n, block) in self.blocks.iter().enumerate() {
            if at < block.heights.len() {
                return Some((n, at, top));
            }
            at -= block.heights.len();
            top += block.sum;
        }
        None
    }
    /// The height of a row, or zero after the last one.
    pub fn height(&self, at: usize) -> f32 {
        self.find(at)
            .map_or(0., |(n, at, _)| self.blocks[n].heights[at])
    }
    /// Where a row starts. For the length of the list, this is the end.
    pub fn top(&self, at: usize) -> f64 {
        self.find(at).map_or_else(
            || self.total(),
            |(n, at, top)| {
                let before = &self.blocks[n].heights[..at];
                top + before.iter().copied().map(f64::from).sum::<f64>()
            },
        )
    }
    /// The first row that ends after `y`, or the length of the list.
    pub fn row_at(&self, y: f64) -> usize {
        let (mut row, mut top) = (0, 0.);
        for block in &self.blocks {
            if top + block.sum <= y {
                row += block.heights.len();
                top += block.sum;
                continue;
            }
            for height in &block.heights {
                top += f64::from(*height);
                if top > y {
                    return row;
                }
                row += 1;
            }
        }
        row
    }
    /// The heights of a row and all after it.
    pub fn heights_from(&self, at: usize) -> impl Iterator<Item = f32> + '_ {
        let (n, at, _) = self.find(at).unwrap_or((self.blocks.len(), 0, 0.));
        let all = self.blocks[n..].iter().flat_map(|b| b.heights.iter());
        all.skip(at).copied()
    }
    pub fn set(&mut self, at: usize, height: f32) {
        if let Some((n, at, _)) = self.find(at) {
            let block = &mut self.blocks[n];
            let old = std::mem::replace(&mut block.heights[at], height);
            block.sum += f64::from(height) - f64::from(old);
        }
    }
    pub fn insert(&mut self, at: usize, height: f32, slot: Option<u32>) {
        let (n, at) = match self.find(at) {
            Some((n, at, _)) => (n, at),
            None => {
                if self.blocks.is_empty() {
                    self.blocks.push(Block::default());
                }
                let n = self.blocks.len() - 1;
                (n, self.blocks[n].heights.len())
            }
        };
        let block = &mut self.blocks[n];
        block.sum += f64::from(height);
        block.heights.insert(at, height);
        if let Some(slot) = slot {
            block.slots.insert(at, slot);
        }
        self.len += 1;
        if block.heights.len() > MOST {
            let heights = block.heights.split_off(MOST / 2);
            let slots = block.slots.split_off(block.slots.len().min(MOST / 2));
            let sum = heights.iter().copied().map(f64::from).sum();
            block.sum = block.heights.iter().copied().map(f64::from).sum();
            let next = Block {
                sum,
                heights,
                slots,
            };
            self.blocks.insert(n + 1, next);
        }
    }
    /// Removes a row, and returns its height and its slot.
    ///
    /// # Panics
    /// If there is no such row.
    pub fn remove(&mut self, at: usize) -> (f32, Option<u32>) {
        let (n, at, _) = self.find(at).expect("the list has this row");
        let block = &mut self.blocks[n];
        let height = block.heights.remove(at);
        let slot = (!block.slots.is_empty()).then(|| block.slots.remove(at));
        block.sum -= f64::from(height);
        self.len -= 1;
        if block.heights.is_empty() {
            self.blocks.remove(n);
        }
        (height, slot)
    }
}

/// Where the rows of a virtual list are, in logical pixels from the first one. `height` is the
/// one of all rows if they do not differ.
impl Each {
    pub fn row_top(&self, height: f64, row: usize) -> f64 {
        match &self.heights {
            Some(heights) => heights.top(row),
            None => row as f64 * height,
        }
    }
    /// The first row that ends after `y`. It can be after the last one.
    pub fn row_at(&self, height: f64, y: f64) -> usize {
        match &self.heights {
            Some(heights) => heights.row_at(y),
            None => (y.max(0.) / height) as usize,
        }
    }
    /// The first row that starts at `end` or later. Rows that are not measured yet count with the
    /// mean of those in `known` if that is lower, so that there are enough of them.
    pub fn end_of_view(&self, height: f64, end: f64, known: &Range<usize>, first: usize) -> usize {
        let Some(heights) = &self.heights else {
            return (end / height).ceil() as usize;
        };
        let mean = match self.rows.is_measured() && !known.is_empty() {
            true => (heights.top(known.end) - heights.top(known.start)) / known.len() as f64,
            false => f64::INFINITY,
        };
        let mut top = heights.top(first);
        for (at, own) in (first..).zip(heights.heights_from(first)) {
            if top >= end {
                return at;
            }
            let own = f64::from(own);
            top += if known.contains(&at) {
                own
            } else {
                own.min(mean)
            };
        }
        heights.len()
    }
}
impl Tree {
    pub fn one_height(&self, e: u32) -> f64 {
        self.style(e).layout.row_height.into()
    }
    /// The top and the height of a row.
    pub fn row_place(&self, e: u32, row: usize) -> Option<[f64; 2]> {
        let (each, one) = (self.each(e)?, self.one_height(e));
        let height = each.heights.as_ref().map(|h| h.height(row).into());
        Some([each.row_top(one, row), height.unwrap_or(one)])
    }
    /// How far a line up (`by` is -1) or down (1) scrolls: to the next row in a list, or 40 pixels.
    pub fn line_step(&self, e: u32, by: f64, axis: usize) -> f64 {
        /// As a step of a wheel.
        const LINE: f64 = 40.;
        let Some(each) = self.each(e).filter(|_| axis == 1) else {
            return LINE * by;
        };
        let (y, height) = (self.offset(e)[1], self.one_height(e));
        let row = each.row_at(height, y);
        let top = each.row_top(height, row);
        let to = match by > 0. {
            true => each.row_top(height, row + 1),
            false if top < y => top,
            false => each.row_top(height, row.saturating_sub(1)),
        };
        to - y
    }
}
