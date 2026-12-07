//! Groups: `group_ids` on each member lists its groups innermost first (as in Excalidraw).
//! A click selects the outermost group around the shape, or the next group inside the one the
//! user has entered with a double-click.

use std::collections::HashMap;

use oc_model::Element;
use oc_model::element::new_id;
use oc_model::kurbo::Point;

use super::Editor;

impl Editor {
    /// The group a click on `e` selects: the outermost one, or the one just inside the entered group.
    fn group_for(&self, e: &Element) -> Option<String> {
        match &self.entered_group {
            Some(g) => {
                let k = e.group_ids.iter().position(|x| x == g)?;
                k.checked_sub(1).map(|i| e.group_ids[i].clone())
            }
            None => e.group_ids.last().cloned(),
        }
    }

    /// `id` and everything grouped with it at the level a click selects, in z order.
    pub(super) fn expand(&self, id: &str) -> Vec<String> {
        let Some(e) = self.doc.scene.get(id) else { return vec![id.to_string()] };
        match self.group_for(e) {
            Some(g) => self.members(&g),
            None => vec![id.to_string()],
        }
    }

    pub(super) fn members(&self, group: &str) -> Vec<String> {
        self.doc.scene.live().filter(|e| e.group_ids.iter().any(|x| x == group)).map(|e| e.id.clone()).collect()
    }

    /// Leaves an entered group once the selection is no longer inside it.
    pub(super) fn leave_group_unless(&mut self, ids: &[String]) {
        if let Some(g) = &self.entered_group {
            let inside = !ids.is_empty()
                && ids.iter().all(|id| self.doc.scene.get(id).is_some_and(|e| e.group_ids.contains(g)));
            if !inside {
                self.entered_group = None;
            }
        }
    }

    /// Double-click on a grouped shape: enters its group and selects the next level inside it.
    /// Returns false when there is no group to enter there.
    pub fn enter_group(&mut self, screen: Point) -> bool {
        let p = self.camera.to_world(screen);
        let Some(e) = self.doc.scene.hit(p, self.tolerance()).cloned() else { return false };
        let Some(g) = self.group_for(&e) else { return false };
        self.entered_group = Some(g);
        let sel = self.expand(&e.id);
        self.set_selection(sel);
        self.touch_ui();
        true
    }

    pub fn can_group(&self) -> bool {
        self.selection.len() > 1
    }

    pub fn can_ungroup(&self) -> bool {
        self.selected().iter().any(|e| self.group_for(e).is_some())
    }

    /// ⌘G: the selection becomes one group (inside the entered group, if any).
    pub fn group(&mut self) {
        if !self.can_group() {
            return;
        }
        let g = new_id();
        let sel: Vec<Element> = self.selected().into_iter().cloned().collect();
        self.doc.begin("Group");
        for mut e in sel {
            // The new group sits just inside the entered group (or outermost).
            let at = match &self.entered_group {
                Some(outer) => e.group_ids.iter().position(|x| x == outer).unwrap_or(e.group_ids.len()),
                None => e.group_ids.len(),
            };
            e.group_ids.insert(at, g.clone());
            self.doc.put(e);
        }
        self.commit();
    }

    /// ⇧⌘G: removes the group the selection forms; its members stay selected.
    pub fn ungroup(&mut self) {
        let sel: Vec<Element> = self.selected().into_iter().cloned().collect();
        let groups: Vec<String> = sel.iter().filter_map(|e| self.group_for(e)).collect();
        if groups.is_empty() {
            return;
        }
        self.doc.begin("Ungroup");
        for mut e in sel {
            let before = e.group_ids.len();
            e.group_ids.retain(|x| !groups.contains(x));
            if e.group_ids.len() != before {
                self.doc.put(e);
            }
        }
        self.commit();
        self.touch_ui();
    }

    /// Copies get fresh group ids, the same for every member of one group.
    pub(super) fn remap_groups(copies: &mut [Element]) {
        let mut map: HashMap<String, String> = HashMap::new();
        for c in copies {
            for g in &mut c.group_ids {
                *g = map.entry(g.clone()).or_insert_with(new_id).clone();
            }
        }
    }
}
