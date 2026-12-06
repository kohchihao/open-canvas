//! The elements of one canvas in z order, with an R-tree over their world bounds.

use std::collections::HashMap;

use kurbo::{Point, Rect};
use rstar::{AABB, RTree, RTreeObject};

use crate::element::Element;
use crate::geom;
use crate::zindex;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: String,
    env: AABB<[f64; 2]>,
}

impl RTreeObject for Entry {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.env
    }
}

fn aabb(r: Rect) -> AABB<[f64; 2]> {
    AABB::from_corners([r.x0, r.y0], [r.x1, r.y1])
}

#[derive(Default)]
pub struct Scene {
    /// Sorted by (z, id). Deleted elements stay as tombstones (for sync and undo).
    elements: Vec<Element>,
    index: HashMap<String, usize>,
    tree: RTree<Entry>,
    boxes: HashMap<String, AABB<[f64; 2]>>,
}

impl Scene {
    pub fn from_elements(mut elements: Vec<Element>) -> Self {
        elements.sort_by(|a, b| (&a.z, &a.id).cmp(&(&b.z, &b.id)));
        let mut s = Self { elements, ..Default::default() };
        s.reindex();
        s.rebuild_tree();
        s
    }

    fn reindex(&mut self) {
        self.index = self.elements.iter().enumerate().map(|(i, e)| (e.id.clone(), i)).collect();
    }

    fn rebuild_tree(&mut self) {
        self.boxes.clear();
        let entries: Vec<Entry> = self
            .elements
            .iter()
            .filter(|e| !e.is_deleted)
            .map(|e| {
                let env = aabb(e.world_bounds());
                self.boxes.insert(e.id.clone(), env);
                Entry { id: e.id.clone(), env }
            })
            .collect();
        self.tree = RTree::bulk_load(entries);
    }

    fn untrack(&mut self, id: &str) {
        if let Some(env) = self.boxes.remove(id) {
            self.tree.remove(&Entry { id: id.to_string(), env });
        }
    }

    fn track(&mut self, e: &Element) {
        if !e.is_deleted {
            let env = aabb(e.world_bounds());
            self.boxes.insert(e.id.clone(), env);
            self.tree.insert(Entry { id: e.id.clone(), env });
        }
    }

    /// All elements in z order, deleted ones included.
    pub fn all(&self) -> &[Element] {
        &self.elements
    }

    /// Live (not deleted) elements in z order.
    pub fn live(&self) -> impl Iterator<Item = &Element> {
        self.elements.iter().filter(|e| !e.is_deleted)
    }

    pub fn len_live(&self) -> usize {
        self.boxes.len()
    }

    pub fn get(&self, id: &str) -> Option<&Element> {
        self.index.get(id).map(|&i| &self.elements[i])
    }

    /// Inserts or replaces an element, keeping z order and the R-tree up to date.
    pub fn put(&mut self, e: Element) {
        self.untrack(&e.id);
        self.track(&e);
        match self.index.get(&e.id).copied() {
            Some(i) if self.elements[i].z == e.z => self.elements[i] = e,
            Some(i) => {
                self.elements.remove(i);
                self.insert_sorted(e);
            }
            None => self.insert_sorted(e),
        }
    }

    fn insert_sorted(&mut self, e: Element) {
        let pos = self
            .elements
            .partition_point(|x| (&x.z, &x.id) < (&e.z, &e.id));
        let at_end = pos == self.elements.len();
        let id = e.id.clone();
        self.elements.insert(pos, e);
        if at_end {
            self.index.insert(id, pos);
        } else {
            self.reindex();
        }
    }

    /// Adds many new elements at once (faster than `put` one by one).
    pub fn extend(&mut self, new: Vec<Element>) {
        self.elements.extend(new);
        self.elements.sort_by(|a, b| (&a.z, &a.id).cmp(&(&b.z, &b.id)));
        self.reindex();
        self.rebuild_tree();
    }

    /// Indices (z order) of live elements whose bounds meet `r`.
    pub fn query(&self, r: Rect) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .tree
            .locate_in_envelope_intersecting(aabb(r))
            .filter_map(|en| self.index.get(&en.id).copied())
            .collect();
        v.sort_unstable();
        v
    }

    pub fn at(&self, i: usize) -> &Element {
        &self.elements[i]
    }

    /// The topmost element under a world point.
    pub fn hit(&self, p: Point, tolerance: f64) -> Option<&Element> {
        let r = Rect::from_center_size(p, (tolerance * 2.0, tolerance * 2.0));
        self.query(r)
            .into_iter()
            .rev()
            .map(|i| &self.elements[i])
            .find(|e| geom::hit_test(e, p, tolerance))
    }

    /// Ids of live elements entirely inside `r`.
    pub fn in_rect(&self, r: Rect) -> Vec<String> {
        self.query(r)
            .into_iter()
            .map(|i| &self.elements[i])
            .filter(|e| geom::inside(e, r))
            .map(|e| e.id.clone())
            .collect()
    }

    /// A z key above every element.
    pub fn next_z(&self) -> String {
        zindex::key_between(self.elements.last().map(|e| e.z.as_str()), None)
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.live().map(Element::world_bounds).reduce(|a, b| a.union(b))
    }
}
