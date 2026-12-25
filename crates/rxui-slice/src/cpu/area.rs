//! Rectangles of whole pixels.

/// Left, top, right and bottom. An empty one has no pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area(pub [i32; 4]);
impl Area {
    /// Far more than any target in pixels, and little enough for sums. Everything further away is
    /// as if it was here.
    pub(super) const FAR: f32 = 1e6;
    pub(super) const NONE: Self = Self([0; 4]);

    pub(super) fn new(edges: [f32; 4]) -> Self {
        let [l, t, r, b] = edges.map(|v| v.clamp(-Self::FAR, Self::FAR) as i32);
        Self([l, t, r, b]).checked()
    }
    pub(super) fn of_size(size: [u32; 2]) -> Self {
        Self([0, 0, size[0] as i32, size[1] as i32])
    }
    pub(super) fn checked(self) -> Self {
        if self.is_empty() { Self::NONE } else { self }
    }
    /// Whether it has no pixels.
    pub fn is_empty(self) -> bool {
        let Self([l, t, r, b]) = self;
        l >= r || t >= b
    }
    /// The number of its pixels.
    pub fn pixels(self) -> usize {
        let Self([l, t, r, b]) = self;
        (r - l) as usize * (b - t) as usize
    }
    /// The pixels in both.
    pub(super) fn and(self, other: Self) -> Self {
        let (Self(a), Self(b)) = (self, other);
        Self([
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ])
        .checked()
    }
    /// The smallest one around both.
    pub(super) fn around(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let (Self(a), Self(b)) = (self, other);
        Self([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])
    }
    /// Whether they share a pixel. Neither may be empty.
    #[inline(always)]
    pub(super) fn meets(self, other: Self) -> bool {
        let (Self(a), Self(b)) = (self, other);
        (a[0] < b[2]) & (b[0] < a[2]) & (a[1] < b[3]) & (b[1] < a[3])
    }
    /// What is left without a part of it, as up to four areas.
    pub(super) fn without(self, part: Self) -> impl Iterator<Item = Self> {
        let Self([l, t, r, b]) = self;
        let parts = match part.is_empty() {
            true => [self.0, [0; 4], [0; 4], [0; 4]],
            false => {
                let Self([left, top, right, bottom]) = part;
                [
                    [l, t, r, top],
                    [l, top, left, bottom],
                    [right, top, r, bottom],
                    [l, bottom, r, b],
                ]
            }
        };
        parts.into_iter().map(Self).filter(|a| !a.is_empty())
    }
    pub(super) fn contains(self, other: Self) -> bool {
        let (Self(a), Self(b)) = (self, other);
        a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3]
    }
    pub(super) fn has(self, x: i32, y: i32) -> bool {
        self.contains(Self([x, y, x + 1, y + 1]))
    }
    pub(super) fn moved(self, [x, y]: [i32; 2]) -> Self {
        let Self([l, t, r, b]) = self;
        if self.is_empty() {
            return self;
        }
        Self([l + x, t + y, r + x, b + y])
    }
}

/// Areas that have to be drawn again.
#[derive(Clone, Debug, Default)]
pub(super) struct Damage {
    pub areas: Vec<Area>,
    /// How often [`Self::EXTRA`] doubled, because there were too many areas.
    doublings: u32,
}
impl Damage {
    /// More areas cost more to look up than they save.
    const MOST: usize = 32;
    /// Pixels that drawing an area costs in addition to its own.
    const EXTRA: usize = 1000;

    pub fn clear(&mut self) {
        self.areas.clear();
        self.doublings = 0;
    }
    /// Adds an area, and joins it with others if one larger area is less work.
    ///
    /// If there are too many, each one has to be worth more from then on. So areas near each other
    /// join first, and two far ones never have to because one of them came last.
    pub fn add(&mut self, mut area: Area) {
        if area.is_empty() {
            return;
        }
        // What was added last is often near.
        while let Some(at) = (self.areas.iter()).rposition(|a| self.is_better(*a, area)) {
            area = area.around(self.areas.swap_remove(at));
        }
        if self.areas.len() < Self::MOST {
            self.areas.push(area);
            return;
        }
        // Areas have less than 2^42 pixels, so at some time all of them join.
        self.doublings += 1;
        for area in std::mem::take(&mut self.areas) {
            self.add(area);
        }
        self.add(area);
    }
    fn is_better(&self, a: Area, b: Area) -> bool {
        a.around(b).pixels() <= a.pixels() + b.pixels() + (Self::EXTRA << self.doublings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_areas_join_with_their_neighbors() {
        let mut damage = Damage::default();
        // Four groups of 25 small areas in the corners of a large window, in turns.
        for i in 0..25 {
            for [x, y] in [[0, 0], [3000, 0], [0, 2000], [3000, 2000]] {
                let [x, y] = [x + i % 5 * 60, y + i / 5 * 60];
                damage.add(Area([x, y, x + 10, y + 10]));
            }
        }
        assert!(damage.areas.len() <= Damage::MOST);
        let pixels: usize = damage.areas.iter().map(|a| a.pixels()).sum();
        assert!(pixels <= 4 * 250 * 250, "{damage:?}");
        // The next frame starts with the old price.
        damage.clear();
        damage.add(Area([0, 0, 10, 10]));
        damage.add(Area([60, 0, 70, 10]));
        assert_eq!(damage.areas.len(), 1);
        damage.add(Area([200, 0, 210, 10]));
        assert_eq!(damage.areas.len(), 2);
    }
    #[test]
    fn the_farthest_areas_join_at_last() {
        let mut damage = Damage::default();
        for i in 0..200 {
            let [x, y] = [i * 7919 % 200, i * 104_729 % 199].map(|v| v * 10_000 - 1_000_000);
            damage.add(Area([x, y, x + 1, y + 1]));
        }
        assert!((1..=Damage::MOST).contains(&damage.areas.len()));
    }
}
