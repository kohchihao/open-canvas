//! Object menu: stacking order, align, distribute, lock, remove frame. Each is one undo step.
//! Align and distribute treat a group (at the level a click selects) as one unit.

use std::collections::HashSet;

use oc_model::kurbo::{Rect, Vec2};
use oc_model::{Element, zindex};

use super::{Editor, ids};

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Front,
    Forward,
    Backward,
    Back,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignTo {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

fn bbox(es: &[&Element]) -> Rect {
    es.iter()
        .map(|e| e.transform().transform_rect_bbox(e.local_rect()))
        .reduce(|a, b| a.union(b))
        .unwrap_or_default()
}

impl Editor {
    /// The selection split into units: each group a click would select, or a lone shape.
    fn units(&self) -> Vec<Vec<String>> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for e in self.selected() {
            if seen.contains(&e.id) {
                continue;
            }
            let unit: Vec<String> = self.expand(&e.id).into_iter().filter(|id| self.selection.contains(id)).collect();
            for id in &unit {
                seen.insert(id.clone());
            }
            out.push(unit);
        }
        out
    }

    fn unit_box(&self, unit: &[String]) -> Rect {
        let es: Vec<&Element> = unit.iter().filter_map(|id| self.doc.scene.get(id)).collect();
        bbox(&es)
    }

    pub fn can_align(&self) -> bool {
        self.units().len() >= 2
    }

    pub fn can_distribute(&self) -> bool {
        self.units().len() >= 3
    }

    /// Moves each unit by its offset (and frames' shapes along), re-routing bound lines.
    fn shift_units(&mut self, label: &str, moves: Vec<(Vec<String>, Vec2)>) {
        let moves: Vec<_> = moves.into_iter().filter(|(_, d)| d.hypot() > 1e-9).collect();
        if moves.is_empty() {
            return;
        }
        self.doc.begin(label);
        let mut moved = Vec::new();
        for (unit, d) in moves {
            let mut es: Vec<Element> = unit.iter().filter_map(|id| self.doc.scene.get(id)).filter(|e| !e.locked).cloned().collect();
            es.extend(self.frame_children(&ids(&es)));
            for mut e in es {
                e.x += d.x;
                e.y += d.y;
                moved.push(e.id.clone());
                self.doc.put(e);
            }
        }
        self.follow(&moved);
        let sel = self.selection.clone();
        self.update_frames(&sel);
        self.commit();
    }

    pub fn align(&mut self, to: AlignTo) {
        let units = self.units();
        if units.len() < 2 {
            return;
        }
        let all = units.iter().map(|u| self.unit_box(u)).reduce(|a, b| a.union(b)).unwrap_or_default();
        let moves = units
            .into_iter()
            .map(|u| {
                let b = self.unit_box(&u);
                let d = match to {
                    AlignTo::Left => Vec2::new(all.x0 - b.x0, 0.0),
                    AlignTo::Center => Vec2::new(all.center().x - b.center().x, 0.0),
                    AlignTo::Right => Vec2::new(all.x1 - b.x1, 0.0),
                    AlignTo::Top => Vec2::new(0.0, all.y0 - b.y0),
                    AlignTo::Middle => Vec2::new(0.0, all.center().y - b.center().y),
                    AlignTo::Bottom => Vec2::new(0.0, all.y1 - b.y1),
                };
                (u, d)
            })
            .collect();
        self.shift_units("Align", moves);
    }

    /// Equal gaps between the units, the outermost two staying put.
    pub fn distribute(&mut self, horizontal: bool) {
        let mut units: Vec<(Vec<String>, Rect)> = self.units().into_iter().map(|u| {
            let b = self.unit_box(&u);
            (u, b)
        }).collect();
        if units.len() < 3 {
            return;
        }
        let lo = |r: &Rect| if horizontal { r.x0 } else { r.y0 };
        let hi = |r: &Rect| if horizontal { r.x1 } else { r.y1 };
        let size = |r: &Rect| hi(r) - lo(r);
        units.sort_by(|a, b| (lo(&a.1) + hi(&a.1)).total_cmp(&(lo(&b.1) + hi(&b.1))));
        let start = units.iter().map(|u| lo(&u.1)).fold(f64::MAX, f64::min);
        let end = units.iter().map(|u| hi(&u.1)).fold(f64::MIN, f64::max);
        let total: f64 = units.iter().map(|u| size(&u.1)).sum();
        let gap = (end - start - total) / (units.len() - 1) as f64;
        let mut at = start;
        let moves = units
            .into_iter()
            .map(|(u, b)| {
                let d = at - lo(&b);
                at += size(&b) + gap;
                (u, if horizontal { Vec2::new(d, 0.0) } else { Vec2::new(0.0, d) })
            })
            .collect();
        self.shift_units("Distribute", moves);
    }

    /// Restacks the selection (keeping its own order).
    pub fn arrange(&mut self, order: Order) {
        let mut sel: Vec<Element> = self.selected().into_iter().cloned().collect();
        if sel.is_empty() {
            return;
        }
        sel.sort_by(|a, b| a.z.cmp(&b.z));
        let chosen: HashSet<&str> = sel.iter().map(|e| e.id.as_str()).collect();
        let others: Vec<&Element> = self.doc.scene.live().filter(|e| !chosen.contains(e.id.as_str())).collect();
        let (lo, hi): (Option<String>, Option<String>) = match order {
            Order::Front => (self.doc.scene.all().last().map(|e| e.z.clone()), None),
            Order::Back => (None, self.doc.scene.all().first().map(|e| e.z.clone())),
            Order::Forward => {
                // Just above the first other shape over the selection's top.
                let top = &sel[sel.len() - 1].z;
                let Some(i) = others.iter().position(|e| e.z > *top) else { return };
                (Some(others[i].z.clone()), others.get(i + 1).map(|e| e.z.clone()))
            }
            Order::Backward => {
                let bottom = &sel[0].z;
                let Some(i) = others.iter().rposition(|e| e.z < *bottom) else { return };
                (i.checked_sub(1).map(|j| others[j].z.clone()), Some(others[i].z.clone()))
            }
        };
        // Already there.
        if matches!(order, Order::Front) && lo.as_ref() == Some(&sel[sel.len() - 1].z) && sel.len() == 1 {
            return;
        }
        if matches!(order, Order::Back) && hi.as_ref() == Some(&sel[0].z) && sel.len() == 1 {
            return;
        }
        let keys = zindex::n_keys_between(lo.as_deref(), hi.as_deref(), sel.len());
        let label = match order {
            Order::Front => "Bring to Front",
            Order::Forward => "Bring Forward",
            Order::Backward => "Send Backward",
            Order::Back => "Send to Back",
        };
        self.doc.begin(label);
        for (mut e, z) in sel.into_iter().zip(keys) {
            e.z = z;
            self.doc.put(e);
        }
        self.commit();
        self.touch_ui();
    }

    pub fn all_locked(&self) -> bool {
        let sel = self.selected();
        !sel.is_empty() && sel.iter().all(|e| e.locked)
    }

    /// ⌘L: locks the selection (it stays where it is), or unlocks it when all of it is locked.
    pub fn toggle_lock(&mut self) {
        let lock = !self.all_locked();
        let sel: Vec<Element> = self.selected().into_iter().filter(|e| e.locked != lock).cloned().collect();
        if sel.is_empty() {
            return;
        }
        self.doc.begin(if lock { "Lock" } else { "Unlock" });
        for mut e in sel {
            e.locked = lock;
            self.doc.put(e);
        }
        self.commit();
        self.touch_ui();
    }

    pub fn can_remove_frame(&self) -> bool {
        self.selected().iter().any(|e| Self::is_frame(e))
    }

    /// Deletes the selected frames and keeps their shapes, which become the selection.
    pub fn remove_frame(&mut self) {
        let frames: Vec<String> = self.selected().into_iter().filter(|e| Self::is_frame(e)).map(|e| e.id.clone()).collect();
        if frames.is_empty() {
            return;
        }
        let kids = ids(&self.frame_children(&frames));
        self.doc.begin("Remove Frame");
        self.unbind_deleted(&frames);
        for id in &frames {
            self.doc.delete(id);
        }
        self.commit();
        self.set_selection(kids);
    }
}
