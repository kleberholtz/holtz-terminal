#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    fn axis(self) -> Axis {
        match self {
            Direction::Left | Direction::Right => Axis::Horizontal,
            Direction::Up | Direction::Down => Axis::Vertical,
        }
    }
}

pub const MIN_RATIO: f32 = 0.1;
pub const MAX_RATIO: f32 = 0.9;

#[derive(Debug, Clone)]
pub enum PaneNode<T> {
    Leaf(T),
    Split {
        id: usize,
        axis: Axis,
        ratio: f32,
        first: Box<PaneNode<T>>,
        second: Box<PaneNode<T>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl<T: Clone + PartialEq> PaneNode<T> {
    pub fn leaves(&self) -> Vec<T> {
        let mut out = Vec::new();
        self.collect_leaves(&mut out);
        out
    }

    fn collect_leaves(&self, out: &mut Vec<T>) {
        match self {
            PaneNode::Leaf(t) => out.push(t.clone()),
            PaneNode::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    pub fn contains(&self, target: &T) -> bool {
        match self {
            PaneNode::Leaf(t) => t == target,
            PaneNode::Split { first, second, .. } => first.contains(target) || second.contains(target),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            PaneNode::Leaf(_) => 1,
            PaneNode::Split { first, second, .. } => first.len() + second.len(),
        }
    }

    pub fn split(&mut self, target: &T, new: T, axis: Axis, id: usize) -> bool {
        match self {
            PaneNode::Leaf(t) if t == target => {
                let old = PaneNode::Leaf(t.clone());
                *self = PaneNode::Split {
                    id,
                    axis,
                    ratio: 0.5,
                    first: Box::new(old),
                    second: Box::new(PaneNode::Leaf(new)),
                };
                true
            }
            PaneNode::Leaf(_) => false,
            PaneNode::Split { first, second, .. } => {
                if first.contains(target) {
                    first.split(target, new, axis, id)
                } else {
                    second.split(target, new, axis, id)
                }
            }
        }
    }

    pub fn without(self, target: &T) -> Option<PaneNode<T>> {
        match self {
            PaneNode::Leaf(t) => (t != *target).then_some(PaneNode::Leaf(t)),
            PaneNode::Split { id, axis, ratio, first, second } => {
                match (first.without(target), second.without(target)) {
                    (Some(a), Some(b)) => Some(PaneNode::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(a),
                        second: Box::new(b),
                    }),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                }
            }
        }
    }

    pub fn set_ratio(&mut self, split_id: usize, value: f32) -> bool {
        match self {
            PaneNode::Leaf(_) => false,
            PaneNode::Split { id, ratio, first, second, .. } => {
                if *id == split_id {
                    *ratio = value.clamp(MIN_RATIO, MAX_RATIO);
                    true
                } else {
                    first.set_ratio(split_id, value) || second.set_ratio(split_id, value)
                }
            }
        }
    }

    pub fn resize(&mut self, target: &T, direction: Direction, delta: f32) -> bool {
        match self {
            PaneNode::Leaf(_) => false,
            PaneNode::Split { axis, ratio, first, second, .. } => {
                let in_first = first.contains(target);
                if !in_first && !second.contains(target) {
                    return false;
                }
                let child = if in_first { first } else { second };
                if child.resize(target, direction, delta) {
                    return true;
                }
                if *axis != direction.axis() {
                    return false;
                }
                let sign = match direction {
                    Direction::Right | Direction::Down => 1.0,
                    Direction::Left | Direction::Up => -1.0,
                };
                *ratio = (*ratio + sign * delta).clamp(MIN_RATIO, MAX_RATIO);
                true
            }
        }
    }

    pub fn rects(&self) -> Vec<(T, Rect)> {
        let mut out = Vec::new();
        self.collect_rects(Rect { x: 0., y: 0., w: 1., h: 1. }, &mut out);
        out
    }

    fn collect_rects(&self, r: Rect, out: &mut Vec<(T, Rect)>) {
        match self {
            PaneNode::Leaf(t) => out.push((t.clone(), r)),
            PaneNode::Split { axis, ratio, first, second, .. } => {
                let (a, b) = match axis {
                    Axis::Horizontal => {
                        let w = r.w * ratio;
                        (Rect { w, ..r }, Rect { x: r.x + w, w: r.w - w, ..r })
                    }
                    Axis::Vertical => {
                        let h = r.h * ratio;
                        (Rect { h, ..r }, Rect { y: r.y + h, h: r.h - h, ..r })
                    }
                };
                first.collect_rects(a, out);
                second.collect_rects(b, out);
            }
        }
    }

    pub fn neighbor(&self, from: &T, direction: Direction) -> Option<T> {
        const EPS: f32 = 1e-4;
        let rects = self.rects();
        let (_, me) = rects.iter().find(|(t, _)| t == from)?;
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.);
        rects
            .iter()
            .filter(|(t, _)| t != from)
            .filter_map(|(t, r)| {
                let (touches, shared) = match direction {
                    Direction::Left => ((r.x + r.w - me.x).abs() < EPS, overlap(me.y, me.y + me.h, r.y, r.y + r.h)),
                    Direction::Right => ((me.x + me.w - r.x).abs() < EPS, overlap(me.y, me.y + me.h, r.y, r.y + r.h)),
                    Direction::Up => ((r.y + r.h - me.y).abs() < EPS, overlap(me.x, me.x + me.w, r.x, r.x + r.w)),
                    Direction::Down => ((me.y + me.h - r.y).abs() < EPS, overlap(me.x, me.x + me.w, r.x, r.x + r.w)),
                };
                (touches && shared > EPS).then(|| (t.clone(), shared))
            })
            .min_by(|a, b| b.1.total_cmp(&a.1))
            .map(|(t, _)| t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_remove() {
        let mut tree = PaneNode::Leaf(1);
        assert!(tree.split(&1, 2, Axis::Horizontal, 10));
        assert!(tree.split(&2, 3, Axis::Vertical, 11));
        assert_eq!(tree.leaves(), vec![1, 2, 3]);

        let tree = tree.without(&2).unwrap();
        assert_eq!(tree.leaves(), vec![1, 3]);
        let tree = tree.without(&1).unwrap();
        assert!(matches!(tree, PaneNode::Leaf(3)));
        assert!(tree.without(&3).is_none());
    }

    #[test]
    fn neighbors() {
        let mut tree = PaneNode::Leaf(1);
        tree.split(&1, 2, Axis::Horizontal, 0);
        tree.split(&2, 3, Axis::Vertical, 1);
        assert_eq!(tree.neighbor(&1, Direction::Right), Some(2));
        assert_eq!(tree.neighbor(&3, Direction::Left), Some(1));
        assert_eq!(tree.neighbor(&2, Direction::Down), Some(3));
        assert_eq!(tree.neighbor(&3, Direction::Up), Some(2));
        assert_eq!(tree.neighbor(&1, Direction::Left), None);
    }

    #[test]
    fn resize_uses_matching_axis() {
        let mut tree = PaneNode::Leaf(1);
        tree.split(&1, 2, Axis::Horizontal, 0);
        tree.split(&2, 3, Axis::Vertical, 1);
        assert!(tree.resize(&3, Direction::Left, 0.1));
        let PaneNode::Split { ratio, second, .. } = &tree else { panic!() };
        assert!((ratio - 0.4).abs() < 1e-6);
        let PaneNode::Split { ratio: inner, .. } = second.as_ref() else { panic!() };
        assert!((inner - 0.5).abs() < 1e-6);
        assert!(tree.resize(&3, Direction::Up, 0.2));
        let PaneNode::Split { second, .. } = &tree else { panic!() };
        let PaneNode::Split { ratio: inner, .. } = second.as_ref() else { panic!() };
        assert!((inner - 0.3).abs() < 1e-6);
    }

    #[test]
    fn ratio_is_clamped() {
        let mut tree = PaneNode::Leaf(1);
        tree.split(&1, 2, Axis::Horizontal, 7);
        tree.set_ratio(7, 2.0);
        let PaneNode::Split { ratio, .. } = tree else { panic!() };
        assert_eq!(ratio, MAX_RATIO);
    }
}
