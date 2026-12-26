//! Tells from the screen itself whether a page is under its picture.
//!
//! The engine can say that a page drew, and a capture by the engine can show
//! the page, while the screen still has the empty ground there: with a busy
//! graphics card, the ground stayed for up to 2 s after such a capture
//! (recorded). So the picture (`app/look_ui.rs`) has some clear pixels, the
//! spots, and the screen is read there. A spot shows what is under the
//! picture. When the spots show what the picture had in them, the page is on
//! screen, exactly in its place, and nobody sees the change.
//!
//! The spots come in pairs: two near pixels of very different colours, as a
//! letter and its ground. In one plain colour the two do not differ, so an
//! empty page never passes. They are single pixels of one narrow column,
//! some tens of pixels apart: reading a column of the screen takes one frame,
//! and as few pixels cannot be seen by eye.

/// The width of the column of the screen that is read, in pixels.
pub const COLUMN: usize = 16;
/// The columns that are examined for spots.
const COLUMNS: usize = 12;
/// The column has this many parts, one over the other. The engine draws a
/// page in tiles as wide as the page: each part must be there.
const PARTS: usize = 8;
const PAIRS_IN_A_PART: usize = 3;
/// With pairs in fewer parts, the picture says too little.
const LEAST_PARTS: usize = 4;
const LEAST_PAIRS: usize = 8;
/// The difference of the two colours of a pair, in one channel.
const CONTRAST: u8 = 96;
/// The rows between two pairs.
const APART: usize = 6;
/// A pair is right when its two pixels differ as in the picture, the same way
/// round, by at least this part. The colours themselves are not compared: the
/// picture is a JPEG, and on thin letters they were wrong by 38 of 128
/// (measured on Wikipedia: 40 of 71 pairs passed by colour, 63 this way).
const KEPT_PERCENT: i32 = 40;
/// A part of the column is there when this share of its pairs is right.
const ENOUGH_PERCENT: usize = 60;
/// This many parts can be wrong: a video, a caret or a clock. A tile of the
/// page that is missing takes two parts at least.
const WRONG_PARTS: usize = 1;

/// One clear pixel of the picture, from the left of the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub x: usize,
    pub y: usize,
    /// The colour of the picture there (BGR), and the one of its pair.
    pub own: [u8; 3],
    pub other: [u8; 3],
}

/// The spots of a picture: where its column is, and how high.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spots {
    pub left: usize,
    pub height: usize,
    pub list: Vec<Spot>,
}

/// What the screen has under the spots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// The page of the picture, in its place.
    Page,
    /// One colour: nothing is drawn there.
    Empty,
    /// Something else: the page changed, or something is over it.
    Other,
}

fn apart(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0)
}

fn bgr(data: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
    let at = (y * width + x) * 4;
    data.get(at..at + 3).and_then(|c| c.try_into().ok()).unwrap_or_default()
}

/// Finds the spots of a picture (BGRA rows of `width` pixels). `None`: too
/// little contrast to tell the page from its ground.
pub fn find(data: &[u8], width: usize, height: usize) -> Option<Spots> {
    // Not the sides: the scroll bar and the round corners are there.
    let span = width.checked_sub(COLUMN * 4)?;
    let mut best: Option<((usize, usize), Spots)> = None;
    for n in 0..COLUMNS {
        let left = COLUMN * 2 + span * n / COLUMNS;
        let list = pairs(data, width, height, left);
        let parts = (0..PARTS).filter(|p| list.iter().any(|s| s.y * PARTS / height.max(1) == *p)).count();
        let score = (parts, list.len());
        if parts >= LEAST_PARTS
            && list.len() >= 2 * LEAST_PAIRS
            && best.as_ref().is_none_or(|(before, _)| score > *before)
        {
            best = Some((score, Spots { left, height, list }));
        }
    }
    best.map(|(_, spots)| spots)
}

fn pairs(data: &[u8], width: usize, height: usize, left: usize) -> Vec<Spot> {
    let mut list = Vec::new();
    for part in 0..PARTS {
        let (from, to) = (height * part / PARTS, height * (part + 1) / PARTS);
        let mut found = 0;
        let mut y = from;
        while y < to && found < PAIRS_IN_A_PART {
            let pair = (0..COLUMN - 3).step_by(2).flat_map(|x| [(x, x + 2), (x, x + 3)]).find_map(|(a, b)| {
                let (own, other) = (bgr(data, width, left + a, y), bgr(data, width, left + b, y));
                (apart(own, other) >= CONTRAST)
                    .then_some([Spot { x: a, y, own, other }, Spot { x: b, y, own: other, other: own }])
            });
            if let Some(pair) = pair {
                list.extend(pair);
                found += 1;
                // Spread over the part.
                y += APART.max((to - from) / (PAIRS_IN_A_PART + 1));
            } else {
                y += 1;
            }
        }
    }
    list
}

/// Makes the spots clear in the picture (premultiplied BGRA).
pub fn clear(data: &mut [u8], width: usize, spots: &Spots) {
    for spot in &spots.list {
        let at = (spot.y * width + spots.left + spot.x) * 4;
        if let Some(px) = data.get_mut(at..at + 4) {
            px.fill(0);
        }
    }
}

/// Whether two pixels of the screen differ as the two of a spot do.
fn keeps(spot: &Spot, seen: [u8; 3], other: [u8; 3]) -> bool {
    let differ = |a: [u8; 3], b: [u8; 3]| [0, 1, 2].map(|c| i32::from(a[c]) - i32::from(b[c]));
    let (wanted, found) = (differ(spot.own, spot.other), differ(seen, other));
    let most = (0..3).max_by_key(|c| wanted[*c].abs()).unwrap_or(0);
    found[most] * wanted[most].signum() * 100 >= wanted[most].abs() * KEPT_PERCENT
}

/// What the screen shows of two pages together: they are there when both are.
pub fn both(a: Sight, b: Sight) -> Sight {
    match (a, b) {
        (Sight::Page, Sight::Page) => Sight::Page,
        (Sight::Empty, _) | (_, Sight::Empty) => Sight::Empty,
        _ => Sight::Other,
    }
}

/// Says what a column of the screen shows (BGRA rows of `COLUMN` pixels).
pub fn see(spots: &Spots, column: &[u8]) -> Sight {
    let seen: Vec<[u8; 3]> = spots.list.iter().map(|s| bgr(column, COLUMN, s.x, s.y)).collect();
    // Of each part: its pairs, and the ones that are right.
    let mut parts = [(0usize, 0usize); PARTS];
    for (pair, seen) in spots.list.chunks_exact(2).zip(seen.chunks_exact(2)) {
        let part = &mut parts[(pair[0].y * PARTS / spots.height.max(1)).min(PARTS - 1)];
        part.0 += 1;
        part.1 += usize::from(keeps(&pair[0], seen[0], seen[1]));
    }
    let wrong = parts.iter().filter(|(all, right)| right * 100 < all * ENOUGH_PERCENT).count();
    if wrong <= WRONG_PARTS && !spots.list.is_empty() {
        return Sight::Page;
    }
    let first = seen.first().copied().unwrap_or_default();
    if seen.iter().all(|c| apart(*c, first) <= 4) { Sight::Empty } else { Sight::Other }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/spots.rs"]
#[rustfmt::skip]
mod tests;
