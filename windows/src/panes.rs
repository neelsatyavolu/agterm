//! How tabs share the window when split, as the Mac app's `PaneLayout.swift` does it: a tree of
//! splits whose leaves are tab ids. Every pane stays a tab of its own in the strip.

use egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

const MIN_RATIO: f32 = 0.1;
/// The line between two panes.
pub const DIVIDER: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Side by side.
    Columns,
    /// One above the other.
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Node {
    Pane(String),
    /// `ratio` is the first side's share.
    Split { axis: Axis, ratio: f32, first: Box<Node>, second: Box<Node> },
}

/// A line you can drag, and the split it belongs to (which side to take at each level).
pub struct Divider {
    pub path: Vec<bool>,
    pub axis: Axis,
    pub whole: Rect,
    pub line: Rect,
}

impl Node {
    pub fn panes(&self) -> Vec<&str> {
        match self {
            Node::Pane(id) => vec![id],
            Node::Split { first, second, .. } => [first.panes(), second.panes()].concat(),
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.panes().contains(&id)
    }

    /// `id`'s pane halved, with `new` to its right or below it.
    pub fn splitting(self, id: &str, new: &str, axis: Axis) -> Node {
        match self {
            Node::Pane(current) if current == id => Node::Split {
                axis,
                ratio: 0.5,
                first: Box::new(Node::Pane(current)),
                second: Box::new(Node::Pane(new.to_string())),
            },
            Node::Split { axis: a, ratio, first, second } => Node::Split {
                axis: a,
                ratio,
                first: Box::new(first.splitting(id, new, axis)),
                second: Box::new(second.splitting(id, new, axis)),
            },
            pane => pane,
        }
    }

    /// Without `id`, its neighbor taking the space; None when it was the only pane.
    pub fn removing(self, id: &str) -> Option<Node> {
        match self {
            Node::Pane(current) => (current != id).then_some(Node::Pane(current)),
            Node::Split { axis, ratio, first, second } => match (first.removing(id), second.removing(id)) {
                (Some(a), Some(b)) => Some(Node::Split { axis, ratio, first: Box::new(a), second: Box::new(b) }),
                (rest, None) | (None, rest) => rest,
            },
        }
    }

    pub fn with_ratio(self, path: &[bool], new: f32) -> Node {
        match self {
            Node::Split { axis, ratio, first, second } => match path.split_first() {
                None => Node::Split { axis, ratio: new.clamp(MIN_RATIO, 1.0 - MIN_RATIO), first, second },
                Some((false, rest)) => Node::Split { axis, ratio, first: Box::new(first.with_ratio(rest, new)), second },
                Some((true, rest)) => Node::Split { axis, ratio, first, second: Box::new(second.with_ratio(rest, new)) },
            },
            pane => pane,
        }
    }

    /// Where each pane goes in `rect`, and the lines between them.
    pub fn layout(&self, rect: Rect) -> (Vec<(String, Rect)>, Vec<Divider>) {
        let (mut panes, mut dividers) = (Vec::new(), Vec::new());
        self.place(rect, &mut Vec::new(), &mut panes, &mut dividers);
        (panes, dividers)
    }

    fn place(&self, rect: Rect, path: &mut Vec<bool>, panes: &mut Vec<(String, Rect)>, dividers: &mut Vec<Divider>) {
        let (axis, ratio, first, second) = match self {
            Node::Pane(id) => return panes.push((id.clone(), rect)),
            Node::Split { axis, ratio, first, second } => (*axis, *ratio, first, second),
        };
        let (a, b, line) = match axis {
            Axis::Columns => {
                let x = (rect.left() + rect.width() * ratio).round();
                (Rect::from_min_max(rect.min, Pos2::new(x, rect.bottom())), Rect::from_min_max(Pos2::new(x + DIVIDER, rect.top()), rect.max),
                 Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(DIVIDER, rect.height())))
            }
            Axis::Rows => {
                let y = (rect.top() + rect.height() * ratio).round();
                (Rect::from_min_max(rect.min, Pos2::new(rect.right(), y)), Rect::from_min_max(Pos2::new(rect.left(), y + DIVIDER), rect.max),
                 Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), DIVIDER)))
            }
        };
        dividers.push(Divider { path: path.clone(), axis, whole: rect, line });
        for (side, node, part) in [(false, first, a), (true, second, b)] {
            path.push(side);
            node.place(part, path, panes, dividers);
            path.pop();
        }
    }

    /// The pane next to `id` in a direction: the closest one that lines up with it.
    pub fn neighbor(&self, id: &str, direction: Direction) -> Option<String> {
        let (panes, _) = self.layout(Rect::from_min_size(Pos2::ZERO, Vec2::splat(1000.0)));
        let from = panes.iter().find(|(p, _)| p == id)?.1;
        let center = from.center();
        let gap = |r: &Rect| match direction {
            Direction::Left => from.left() - r.right(),
            Direction::Right => r.left() - from.right(),
            Direction::Up => from.top() - r.bottom(),
            Direction::Down => r.top() - from.bottom(),
        };
        let aside = |r: &Rect| match direction {
            Direction::Left | Direction::Right => (r.center().y - center.y).abs(),
            Direction::Up | Direction::Down => (r.center().x - center.x).abs(),
        };
        let ahead = panes.iter().filter(|(p, r)| p != id && gap(r) >= 0.0);
        ahead.min_by(|(_, a), (_, b)| (gap(a), aside(a)).partial_cmp(&(gap(b), aside(b))).expect("finite")).map(|(p, _)| p.clone())
    }
}

/// Only what's still open, with splits of one pane dropped.
pub fn prune(splits: Vec<Node>, open: &[&str]) -> Vec<Node> {
    let keep = |node: Node| {
        let gone: Vec<String> = node.panes().iter().filter(|p| !open.contains(p)).map(|p| p.to_string()).collect();
        gone.iter().try_fold(node, |n, id| n.removing(id))
    };
    splits.into_iter().filter_map(keep).filter(|n| n.panes().len() > 1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> Node {
        Node::Pane(id.into())
    }

    fn three() -> Node {
        pane("a").splitting("a", "b", Axis::Columns).splitting("b", "c", Axis::Rows)
    }

    #[test]
    fn splits_and_closes() {
        assert_eq!(three().panes(), ["a", "b", "c"]);
        assert_eq!(three().removing("b").unwrap(), pane("a").splitting("a", "c", Axis::Columns));
        assert_eq!(pane("a").removing("a"), None);
        assert_eq!(prune(vec![three(), pane("x").splitting("x", "y", Axis::Rows)], &["a", "c", "x"]).len(), 1);
    }

    #[test]
    fn lays_out_and_moves_between_panes() {
        let node = three().with_ratio(&[], 0.25);
        let (panes, dividers) = node.layout(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0)));
        assert_eq!(panes[0].1.width(), 100.0);
        assert_eq!(panes[2].1.top(), 100.0 + DIVIDER);
        assert_eq!(dividers.len(), 2);
        assert_eq!(dividers[1].path, [true]);
        assert_eq!(three().neighbor("a", Direction::Right).as_deref(), Some("b"));
        assert_eq!(three().neighbor("c", Direction::Left).as_deref(), Some("a"));
        assert_eq!(three().neighbor("b", Direction::Down).as_deref(), Some("c"));
        assert_eq!(three().neighbor("a", Direction::Left), None);
    }

    #[test]
    fn a_ratio_never_hides_a_pane() {
        let Node::Split { ratio, .. } = three().with_ratio(&[], 0.0) else { panic!() };
        assert_eq!(ratio, MIN_RATIO);
    }
}
