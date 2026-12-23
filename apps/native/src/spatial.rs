//! Arrow keys move the focus to the nearest control in that direction, on every page (ADR-0018). Slint only has Tab
//! order, so this walks its item tree through `i-slint-core`, whose version is pinned to Slint's.
use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode};
use i_slint_core::items::{Clip, FocusReason, FocusScope, TextInput};
use i_slint_core::window::WindowInner;
use std::ops::ControlFlow;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    /// The arrow key at the start of a key event's text.
    pub fn from_key(text: &str) -> Option<Self> {
        use slint::platform::Key;
        let c = text.chars().next()?;
        [
            (Key::UpArrow, Self::Up),
            (Key::DownArrow, Self::Down),
            (Key::LeftArrow, Self::Left),
            (Key::RightArrow, Self::Right),
        ]
        .into_iter()
        .find(|(k, _)| char::from(*k) == c)
        .map(|(_, d)| d)
    }
}

/// Where a control is, in logical window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// In the sidebar. Its position alone does not tell: posters scroll away beneath it.
    pub in_side: bool,
}

impl Spot {
    fn right(self) -> f32 {
        self.x + self.w
    }
    fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// The parts of the main window. Moving down a page never ends in the sidebar beside it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Area {
    Title,
    Side,
    Page,
}

const TITLE_H: f32 = 40.0;
/// Taller than any button or chip: a poster, an episode, a hero.
const CARD_H: f32 = 120.0;

fn area(s: Spot) -> Area {
    if s.y + s.h / 2.0 < TITLE_H {
        Area::Title
    } else if s.in_side {
        Area::Side
    } else {
        Area::Page
    }
}

/// The empty space between two spans; 0 when they overlap.
fn gap(a: (f32, f32), b: (f32, f32)) -> f32 {
    (b.0 - a.1).max(a.0 - b.1).max(0.0)
}

/// The best target from `from` in direction `dir`. `side` is the sidebar's width, `width` the window's.
fn pick(from: Spot, dir: Dir, side: f32, width: f32, spots: &[Spot]) -> Option<usize> {
    // Focus rings and borders may overlap by a few pixels.
    const SLACK: f32 = 6.0;
    let here = area(from);
    let vertical = matches!(dir, Dir::Up | Dir::Down);
    let score = |s: Spot| -> Option<f32> {
        let there = area(s);
        let ahead = match dir {
            Dir::Up => from.y - s.bottom(),
            Dir::Down => s.y - from.bottom(),
            Dir::Left => from.x - s.right(),
            Dir::Right => s.x - from.right(),
        };
        if ahead < -SLACK {
            return None;
        }
        let (across, centre) = if vertical {
            // The sidebar and the page only meet sideways, and a card scrolled out of its row is not below anything.
            let beside = matches!((here, there), (Area::Side, Area::Page) | (Area::Page, Area::Side));
            let left = if there == Area::Page { side } else { 0.0 };
            if beside || s.right() <= left || s.x >= width {
                return None;
            }
            (
                gap((from.x, from.right()), (s.x, s.right())),
                (s.x + s.w / 2.0 - from.x - from.w / 2.0).abs(),
            )
        } else {
            let across = gap((from.y, from.bottom()), (s.y, s.bottom()));
            // Sideways stays on the line, except between the sidebar and the page.
            if (here == there && across > 0.0) || (here != there && (here == Area::Title || there == Area::Title)) {
                return None;
            }
            (across, (s.y + s.h / 2.0 - from.y - from.h / 2.0).abs())
        };
        // Leaving for the sidebar is the last resort.
        let away = if here != there { 10_000.0 } else { 0.0 };
        Some(away + ahead.max(0.0) + across * 0.35 + centre * 0.02)
    };
    let best = |ok: &dyn Fn(Spot) -> bool| {
        spots
            .iter()
            .enumerate()
            .filter(|(_, s)| ok(**s))
            .filter_map(|(i, s)| Some((i, score(*s)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let first = best(&|_| true)?;
    // From one row of cards straight to the next: its title ("explore all") is one step up from there.
    let title = spots[first];
    if dir == Dir::Down && from.h >= CARD_H && title.h < CARD_H {
        let end = title.bottom();
        return best(&|s| s.h >= CARD_H && s.y >= end - SLACK && s.y <= end + 24.0).or(Some(first));
    }
    Some(first)
}

fn spot(item: &ItemRc) -> Spot {
    let g = item.geometry();
    let at = item.map_to_window(g.origin);
    Spot {
        x: at.x,
        y: at.y,
        w: g.size.width,
        h: g.size.height,
        in_side: false,
    }
}

fn parents(item: &ItemRc) -> impl Iterator<Item = ItemRc> {
    std::iter::successors(item.parent_item(ParentItemTraversalMode::StopAtPopups), |i| {
        i.parent_item(ParentItemTraversalMode::StopAtPopups)
    })
}

/// `visible: false` somewhere above it. A control that is only scrolled out of view does not count as hidden.
fn hidden(item: &ItemRc) -> bool {
    parents(item).any(|i| {
        i.downcast::<Clip>()
            .is_some_and(|c| c.as_pin_ref().is_visibility_clip() && c.as_pin_ref().clip())
    })
}

/// Part of the panel along the window's left edge, `side` wide.
fn in_side(item: &ItemRc, side: f32, height: f32) -> bool {
    side > 0.0
        && parents(item).any(|i| {
            let s = spot(&i);
            s.x.abs() < 1.0 && s.right() <= side + 1.0 && s.h > height / 2.0
        })
}

/// Whole-window key scopes hold the shortcuts; they are not controls.
fn covers(s: Spot, size: (f32, f32)) -> bool {
    s.w >= size.0 * 0.9 && s.h >= size.1 * 0.85
}

fn size(w: &slint::Window) -> (f32, f32) {
    let s = w.size().to_logical(w.scale_factor());
    (s.width, s.height)
}

fn controls(w: &slint::Window, side: f32) -> Vec<(ItemRc, Spot)> {
    let mut found = Vec::new();
    let Some(root) = WindowInner::from_pub(w).window_item_rc() else {
        return found;
    };
    let size = size(w);
    root.visit_descendants(|item| {
        let takes = item.downcast::<FocusScope>().is_some_and(|f| {
            let f = f.as_pin_ref();
            f.enabled() && f.focus_on_tab_navigation()
        }) || item.downcast::<TextInput>().is_some_and(|t| {
            let t = t.as_pin_ref();
            t.enabled() && !t.read_only()
        });
        if takes {
            let s = spot(item);
            if s.w > 1.0 && s.h > 1.0 && !covers(s, size) && !hidden(item) {
                let in_side = in_side(item, side, size.1);
                found.push((item.clone(), Spot { in_side, ..s }));
            }
        }
        ControlFlow::<()>::Continue(())
    });
    found
}

fn focused(w: &slint::Window) -> Option<ItemRc> {
    WindowInner::from_pub(w).focus_item.borrow().upgrade()
}

fn from_focus(w: &slint::Window, side: f32) -> Option<Spot> {
    let item = focused(w)?;
    let in_side = in_side(&item, side, size(w).1);
    Some(Spot { in_side, ..spot(&item) })
}

/// Where the focused control is, when it is one of the page's.
pub fn focus_spot(w: &slint::Window, side: f32) -> Option<Spot> {
    from_focus(w, side).filter(|s| !covers(*s, size(w)) && area(*s) == Area::Page)
}

/// Focus the control that stands where `was` stood: Back finds the card it left, or the next one in the same row.
pub fn refocus(w: &slint::Window, side: f32, was: Spot) -> bool {
    let all = controls(w, side);
    let same = all
        .iter()
        .filter(|(_, s)| area(*s) == Area::Page && (s.h - was.h).abs() < 4.0 && (s.y - was.y).abs() < 24.0)
        .min_by(|(_, a), (_, b)| (a.x - was.x).abs().total_cmp(&(b.x - was.x).abs()));
    if let Some((item, _)) = same {
        focus(w, item);
    }
    same.is_some()
}

/// Is a control focused, not just the window or page around it?
pub fn on_control(w: &slint::Window) -> bool {
    focused(w).is_some_and(|i| !covers(spot(&i), size(w)) && !hidden(&i))
}

/// Is the focus in a text field?
pub fn typing(w: &slint::Window) -> bool {
    focused(w).is_some_and(|i| i.downcast::<TextInput>().is_some())
}

fn focus(w: &slint::Window, item: &ItemRc) {
    WindowInner::from_pub(w).set_focus_item(item, true, FocusReason::TabNavigation);
}

/// Move from the focused control, or from `start` when none is focused. `false` when nothing lies in that direction.
pub fn step(w: &slint::Window, dir: Dir, side: f32, start: Option<Spot>) -> bool {
    let from = if on_control(w) { from_focus(w, side) } else { start };
    let Some(from) = from else {
        return first(w, side, false);
    };
    let all = controls(w, side);
    let spots: Vec<Spot> = all.iter().map(|(_, s)| *s).collect();
    match pick(from, dir, side, size(w).0, &spots) {
        Some(i) => {
            focus(w, &all[i].0);
            true
        }
        None => false,
    }
}

/// Is the focused control the topmost of its page?
pub fn at_top(w: &slint::Window, side: f32) -> bool {
    let Some(from) = from_focus(w, side) else {
        return false;
    };
    let spots: Vec<Spot> = controls(w, side).into_iter().map(|(_, s)| s).collect();
    area(from) == Area::Page
        && pick(from, Dir::Up, side, size(w).0, &spots).is_none_or(|i| area(spots[i]) != Area::Page)
}

/// Focus the first control of the page on screen: the topmost, or the first card with `cards`.
pub fn first(w: &slint::Window, side: f32, cards: bool) -> bool {
    let (width, height) = size(w);
    let all = controls(w, side);
    let top = all
        .iter()
        .filter(|(_, s)| area(*s) == Area::Page)
        .filter(|(_, s)| s.x >= side && s.x < width && s.y >= TITLE_H && s.y < height && (!cards || s.h >= CARD_H))
        .min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    if let Some((item, _)) = top {
        focus(w, item);
    }
    top.is_some()
}

/// Focus the sidebar's first entry.
pub fn sidebar(w: &slint::Window, side: f32) -> bool {
    let all = controls(w, side);
    let top = all
        .iter()
        .filter(|(_, s)| area(*s) == Area::Side)
        .min_by(|(_, a), (_, b)| a.y.total_cmp(&b.y));
    if let Some((item, _)) = top {
        focus(w, item);
    }
    top.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: f32, y: f32, w: f32, h: f32) -> Spot {
        let in_side = w == 200.0;
        Spot { x, y, w, h, in_side }
    }

    #[test]
    fn arrows_follow_the_layout() {
        let all = [
            s(12.0, 200.0, 200.0, 35.0),   // 0 sidebar entry
            s(12.0, 640.0, 200.0, 35.0),   // 1 sidebar, below the last row
            s(272.0, 120.0, 110.0, 44.0),  // 2 hero button
            s(272.0, 200.0, 160.0, 40.0),  // 3 row title
            s(272.0, 250.0, 160.0, 290.0), // 4 poster
            s(448.0, 250.0, 160.0, 290.0), // 5 poster
            s(272.0, 560.0, 160.0, 40.0),  // 6 next row's title
            s(272.0, 610.0, 160.0, 290.0), // 7 next row
            s(96.0, 610.0, 160.0, 290.0),  // 8 next row, scrolled out under the sidebar
            s(460.0, 5.0, 360.0, 30.0),    // 9 search
        ];
        let go = |i: usize, d| pick(all[i], d, 224.0, 1280.0, &all);
        assert_eq!(go(2, Dir::Down), Some(3), "a button goes to the row's title");
        assert_eq!(go(4, Dir::Right), Some(5));
        assert_eq!(go(5, Dir::Down), Some(7), "from row to row, past the title");
        assert_eq!(go(7, Dir::Up), Some(6), "the title is one step up");
        assert_eq!(go(5, Dir::Right), None, "never onto another line");
        assert_eq!(go(4, Dir::Left), Some(0), "the sidebar when the line ends");
        assert_eq!(go(0, Dir::Right), Some(3), "and back to the page");
        assert_eq!(go(7, Dir::Down), None, "never down into the sidebar");
        assert_eq!(go(2, Dir::Up), Some(9), "the search above the page");
        assert_eq!(go(0, Dir::Down), Some(1));
    }
}
