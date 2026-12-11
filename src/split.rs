//! Split View: up to four pages on screen at once, side by side, stacked, or
//! lanes of each. The layout maths are Search's TabSplit (Split.swift, MIT,
//! see LICENSE-Search).

use crate::engine::ViewId;
use serde::{Deserialize, Serialize};

/// The most pages one split holds.
pub const MOST: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Side by side, the first on the left.
    #[default]
    Horizontal,
    /// One above the other, the first on top.
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    /// Lane by lane, and in each lane from its start.
    pub tabs: Vec<ViewId>,
    pub axis: Axis,
    /// How many pages each lane holds.
    pub lanes: Vec<usize>,
    /// Each lane's share along the axis.
    pub sizes: Vec<f64>,
    /// Each page's share of its lane the other way.
    pub across: Vec<f64>,
    pub focused: Option<ViewId>,
}

/// As Search's session files keep a split: its pages by their place in the
/// saved tabs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedSplit {
    pub tabs: Vec<usize>,
    #[serde(default)]
    pub axis: Axis,
    pub sizes: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lanes: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub across: Option<Vec<f64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct R {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A divider: between lanes `lane` and `lane + 1`, or between pages `index`
/// and `index + 1` of lane `lane`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seam {
    Lanes(usize),
    Pages { lane: usize, index: usize },
}

fn even(n: usize) -> Vec<f64> {
    vec![1.0 / n.max(1) as f64; n]
}

impl Split {
    pub fn new(tabs: Vec<ViewId>, focused: Option<ViewId>) -> Split {
        let n = tabs.len();
        Split { tabs, axis: Axis::Horizontal, lanes: vec![1; n], sizes: even(n), across: vec![1.0; n], focused }
    }

    /// From a session's split, given the ids of the saved tabs in order.
    pub fn from_saved(s: &SavedSplit, ids: &[ViewId]) -> Option<Split> {
        let tabs: Vec<ViewId> = s.tabs.iter().filter_map(|&i| ids.get(i).copied()).collect();
        if tabs.len() < 2 || tabs.len() != s.tabs.len() || tabs.len() > MOST {
            return None;
        }
        let mut sp = Split::new(tabs, s.focused.and_then(|i| ids.get(i).copied()));
        sp.axis = s.axis;
        if let Some(l) = s.lanes.as_ref().filter(|l| l.iter().all(|&c| c > 0) && l.iter().sum::<usize>() == sp.tabs.len()) {
            sp.lanes = l.clone();
            sp.sizes = even(l.len());
        }
        if s.sizes.len() == sp.lanes.len() && s.sizes.iter().all(|v| v.is_finite() && *v > 0.0) {
            sp.sizes = s.sizes.clone();
        }
        if let Some(a) = s.across.as_ref().filter(|a| a.len() == sp.tabs.len()) {
            sp.across = a.clone();
        }
        sp.normalize();
        Some(sp)
    }

    pub fn saved(&self, place: impl Fn(ViewId) -> Option<usize>) -> Option<SavedSplit> {
        let tabs: Vec<usize> = self.tabs.iter().filter_map(|&t| place(t)).collect();
        (tabs.len() == self.tabs.len()).then(|| SavedSplit {
            tabs,
            axis: self.axis,
            sizes: self.sizes.clone(),
            focused: self.focused.and_then(&place),
            lanes: (!self.flat()).then(|| self.lanes.clone()),
            across: (!self.flat()).then(|| self.across.clone()),
        })
    }

    pub fn flat(&self) -> bool {
        self.lanes.iter().all(|&c| c == 1)
    }

    pub fn full(&self) -> bool {
        self.tabs.len() >= MOST
    }

    pub fn contains(&self, id: ViewId) -> bool {
        self.tabs.contains(&id)
    }

    /// The places of lane `lane`'s pages.
    fn places(&self, lane: usize) -> std::ops::Range<usize> {
        let start: usize = self.lanes[..lane].iter().sum();
        start..start + self.lanes[lane]
    }

    /// Shares that add up to 1 in each lane and along the axis.
    fn normalize(&mut self) {
        let total: f64 = self.sizes.iter().sum();
        if total > 0.0 {
            self.sizes.iter_mut().for_each(|s| *s /= total);
        } else {
            self.sizes = even(self.lanes.len());
        }
        for lane in 0..self.lanes.len() {
            let r = self.places(lane);
            let t: f64 = self.across[r.clone()].iter().sum();
            for i in r.clone() {
                self.across[i] = if t > 0.0 { self.across[i] / t } else { 1.0 / r.len() as f64 };
            }
        }
    }

    /// Another page in a lane of its own after page `beside`'s lane, or, if
    /// `stacked`, in `beside`'s own lane after it.
    pub fn insert(&mut self, id: ViewId, beside: ViewId, stacked: bool) {
        if self.full() || self.contains(id) {
            return;
        }
        let Some(at) = self.tabs.iter().position(|&t| t == beside) else { return };
        let lane = self.lane_of(at);
        if stacked {
            self.tabs.insert(at + 1, id);
            self.lanes[lane] += 1;
            self.across.insert(at + 1, 1.0);
            // The lane's pages share it evenly.
            for i in self.places(lane) {
                self.across[i] = 1.0;
            }
        } else {
            let end = self.places(lane).end;
            self.tabs.insert(end, id);
            self.across.insert(end, 1.0);
            self.lanes.insert(lane + 1, 1);
            self.sizes = even(self.lanes.len());
        }
        self.normalize();
    }

    fn lane_of(&self, place: usize) -> usize {
        let mut n = 0;
        for (lane, &c) in self.lanes.iter().enumerate() {
            n += c;
            if place < n {
                return lane;
            }
        }
        self.lanes.len().saturating_sub(1)
    }

    /// A page gone; true when the split still has two or more.
    pub fn remove(&mut self, id: ViewId) -> bool {
        let Some(at) = self.tabs.iter().position(|&t| t == id) else { return self.tabs.len() > 1 };
        let lane = self.lane_of(at);
        self.tabs.remove(at);
        self.across.remove(at);
        self.lanes[lane] -= 1;
        if self.lanes[lane] == 0 {
            self.lanes.remove(lane);
            self.sizes.remove(lane);
        }
        if self.focused == Some(id) {
            self.focused = self.tabs.first().copied();
        }
        if !self.tabs.is_empty() {
            self.normalize();
        }
        self.tabs.len() > 1
    }

    /// Where every page and divider goes in a stage `w` by `h`, the pages
    /// `gutter` apart, none under `least` along either way while there is
    /// room.
    pub fn geometry(&self, w: f64, h: f64, gutter: f64, least: f64) -> (Vec<R>, Vec<(Seam, R)>) {
        let wide = self.axis == Axis::Horizontal;
        let (along, other) = if wide { (w, h) } else { (h, w) };
        let lane_lengths = lengths(&self.sizes, along - (self.lanes.len().saturating_sub(1)) as f64 * gutter, least);
        let mut pages = vec![R::default(); self.tabs.len()];
        let mut seams = Vec::new();
        let mut start = 0.0;
        for lane in 0..self.lanes.len() {
            let range = self.places(lane);
            let length = lane_lengths[lane];
            let shares: Vec<f64> = range.clone().map(|i| self.across[i]).collect();
            let page_lengths = lengths(&shares, other - (range.len() - 1) as f64 * gutter, least);
            let mut cross = 0.0;
            for (k, place) in range.clone().enumerate() {
                let l = page_lengths[k];
                pages[place] = if wide { R { x: start, y: cross, w: length, h: l } } else { R { x: cross, y: start, w: l, h: length } };
                cross += l;
                if k < range.len() - 1 {
                    let f = if wide { R { x: start, y: cross, w: length, h: gutter } } else { R { x: cross, y: start, w: gutter, h: length } };
                    seams.push((Seam::Pages { lane, index: k }, f));
                    cross += gutter;
                }
            }
            start += length;
            if lane < self.lanes.len() - 1 {
                let f = if wide { R { x: start, y: 0.0, w: gutter, h: other } } else { R { x: 0.0, y: start, w: other, h: gutter } };
                seams.push((Seam::Lanes(lane), f));
                start += gutter;
            }
        }
        (pages, seams)
    }

    /// A divider dragged to `at` (along its own direction, in the stage):
    /// the two either side of it share what they had between them.
    pub fn drag(&mut self, seam: Seam, at: f64, w: f64, h: f64, gutter: f64, least: f64) {
        let (pages, _) = self.geometry(w, h, gutter, least);
        let wide = self.axis == Axis::Horizontal;
        match seam {
            Seam::Lanes(lane) if lane + 1 < self.lanes.len() => {
                let a = pages[self.places(lane).start];
                let b = pages[self.places(lane + 1).start];
                let (a0, b1) = if wide { (a.x, b.x + b.w) } else { (a.y, b.y + b.h) };
                let room = b1 - a0 - gutter;
                if room <= 2.0 * least {
                    return;
                }
                let first = (at - a0 - gutter / 2.0).clamp(least, room - least);
                let pair = self.sizes[lane] + self.sizes[lane + 1];
                self.sizes[lane] = pair * first / room;
                self.sizes[lane + 1] = pair - self.sizes[lane];
            }
            Seam::Pages { lane, index } => {
                let r = self.places(lane);
                let (i, j) = (r.start + index, r.start + index + 1);
                if j >= r.end {
                    return;
                }
                let (a, b) = (pages[i], pages[j]);
                let (a0, b1) = if wide { (a.y, b.y + b.h) } else { (a.x, b.x + b.w) };
                let room = b1 - a0 - gutter;
                if room <= 2.0 * least {
                    return;
                }
                let first = (at - a0 - gutter / 2.0).clamp(least, room - least);
                let pair = self.across[i] + self.across[j];
                self.across[i] = pair * first / room;
                self.across[j] = pair - self.across[i];
            }
            _ => {}
        }
    }

    /// Side by side becomes stacked and back; lanes of more than one page
    /// keep their shape the other way round.
    pub fn turn(&mut self) {
        self.axis = if self.axis == Axis::Horizontal { Axis::Vertical } else { Axis::Horizontal };
    }

    /// Every page its even share again.
    pub fn even_out(&mut self) {
        self.sizes = even(self.lanes.len());
        for lane in 0..self.lanes.len() {
            let r = self.places(lane);
            let n = r.len();
            for i in r {
                self.across[i] = 1.0 / n as f64;
            }
        }
    }
}

/// Lengths from shares of `room`, none under `least` where there is room
/// for that: what one is short is taken from the others in proportion to
/// what they have over theirs.
fn lengths(shares: &[f64], room: f64, least: f64) -> Vec<f64> {
    if shares.is_empty() {
        return vec![];
    }
    let room = room.max(0.0);
    if shares.len() == 1 {
        return vec![room];
    }
    if shares.len() == 2 && room >= 2.0 * least {
        let first = (room * shares[0]).max(least).min(room - least);
        return vec![first, room - first];
    }
    let mut l: Vec<f64> = shares.iter().map(|s| room * s).collect();
    let short: f64 = l.iter().map(|v| (least - v).max(0.0)).sum();
    if short <= 0.0 {
        return l;
    }
    let spare: f64 = l.iter().map(|v| (v - least).max(0.0)).sum();
    if spare <= 0.0 || room < shares.len() as f64 * least {
        return vec![room / shares.len() as f64; shares.len()];
    }
    l = l.iter().map(|&v| if v < least { least } else { v - (v - least) / spare * short }).collect();
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_side_by_side() {
        let s = Split::new(vec![1, 2], None);
        let (p, seams) = s.geometry(1002.0, 600.0, 2.0, 100.0);
        assert_eq!(p[0], R { x: 0.0, y: 0.0, w: 500.0, h: 600.0 });
        assert_eq!(p[1], R { x: 502.0, y: 0.0, w: 500.0, h: 600.0 });
        assert_eq!(seams.len(), 1);
    }

    #[test]
    fn four_in_two_lanes() {
        let mut s = Split::new(vec![1, 2], None);
        s.insert(3, 1, true);
        s.insert(4, 2, true);
        assert_eq!(s.tabs, vec![1, 3, 2, 4]);
        assert_eq!(s.lanes, vec![2, 2]);
        assert!(s.full());
        let (p, seams) = s.geometry(1002.0, 602.0, 2.0, 100.0);
        assert_eq!(p[1], R { x: 0.0, y: 302.0, w: 500.0, h: 300.0 });
        assert_eq!(seams.len(), 3);
        assert!(s.remove(3));
        assert_eq!(s.lanes, vec![1, 2]);
    }

    #[test]
    fn dragging_a_divider() {
        let mut s = Split::new(vec![1, 2, 3], None);
        s.drag(Seam::Lanes(0), 201.0, 904.0, 500.0, 2.0, 100.0);
        let (p, _) = s.geometry(904.0, 500.0, 2.0, 100.0);
        assert!((p[0].w - 200.0).abs() < 0.01, "{:?}", p[0]);
        assert!((p[2].w - 300.0).abs() < 0.01);
    }

    #[test]
    fn saved_round_trip() {
        let mut s = Split::new(vec![10, 11, 12], Some(11));
        s.insert(13, 12, true);
        let ids = [10, 11, 12, 13];
        let saved = s.saved(|t| ids.iter().position(|&i| i == t)).unwrap();
        let back = Split::from_saved(&saved, &ids).unwrap();
        assert_eq!(back, s);
    }
}
