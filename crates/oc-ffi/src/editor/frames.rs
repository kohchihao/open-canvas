//! Frames: titled areas that own the shapes inside them (`frame_id`), move them along and clip
//! them. A shape belongs to the topmost frame that wholly contains it.

use oc_model::kurbo::Rect;
use oc_model::{Element, FillStyle, Kind, Style, zindex};

use super::{Editor, Tool};

fn bounds(e: &Element) -> Rect {
    e.transform().transform_rect_bbox(e.local_rect())
}

impl Editor {
    pub fn is_frame(e: &Element) -> bool {
        matches!(e.kind, Kind::Frame { .. })
    }

    /// A z key below every shape (frames sit under what they hold).
    pub(super) fn bottom_z(&self) -> String {
        let first = self.doc.scene.all().first().map(|e| e.z.clone());
        zindex::n_keys_between(None, first.as_deref(), 1).remove(0)
    }

    /// "Frame N" for the next frame.
    pub(super) fn next_frame_name(&self) -> String {
        let n = self.doc.scene.live().filter(|e| Self::is_frame(e)).count() + 1;
        format!("Frame {n}")
    }

    /// The topmost frame (not `except`) whose box wholly holds `r`.
    fn frame_around(&self, r: Rect, except: &str) -> Option<String> {
        self.doc
            .scene
            .live()
            .filter(|f| Self::is_frame(f) && f.id != except)
            .filter(|f| {
                let b = bounds(f);
                b.contains(r.origin()) && b.contains(oc_model::kurbo::Point::new(r.x1, r.y1))
            })
            .max_by(|a, b| a.z.cmp(&b.z))
            .map(|f| f.id.clone())
    }

    /// Puts each of `ids` in the frame that holds it (or none), in the open transaction.
    pub(super) fn update_frames(&mut self, ids: &[String]) {
        for id in ids {
            let Some(e) = self.doc.scene.get(id).cloned() else { continue };
            if e.is_deleted || Self::is_frame(&e) {
                continue;
            }
            let f = self.frame_around(bounds(&e), id);
            if f != e.frame_id {
                let mut e = e;
                e.frame_id = f;
                self.doc.put(e);
            }
        }
    }

    /// A new frame takes the shapes it wholly holds.
    pub(super) fn adopt(&mut self, frame: &str) {
        let Some(f) = self.doc.scene.get(frame).cloned() else { return };
        let b = bounds(&f);
        let inside: Vec<Element> = self
            .doc
            .scene
            .live()
            .filter(|e| !Self::is_frame(e) && e.frame_id.is_none())
            .filter(|e| {
                let r = bounds(e);
                b.contains(r.origin()) && b.contains(oc_model::kurbo::Point::new(r.x1, r.y1))
            })
            .cloned()
            .collect();
        for mut e in inside {
            e.frame_id = Some(frame.to_string());
            self.doc.put(e);
        }
    }

    /// Shapes in the frames among `ids` that are not in `ids` themselves (they move along).
    pub fn frame_children(&self, ids: &[String]) -> Vec<Element> {
        let frames: Vec<&String> = ids.iter().filter(|id| self.doc.scene.get(id).is_some_and(Self::is_frame)).collect();
        if frames.is_empty() {
            return Vec::new();
        }
        self.doc
            .scene
            .live()
            .filter(|e| e.frame_id.as_ref().is_some_and(|f| frames.contains(&f)) && !ids.contains(&e.id) && !e.locked)
            .cloned()
            .collect()
    }

    /// Children of deleted frames stay, outside any frame.
    pub(super) fn release_children(&mut self, deleted: &[String]) {
        let orphans: Vec<Element> = self
            .doc
            .scene
            .live()
            .filter(|e| e.frame_id.as_ref().is_some_and(|f| deleted.contains(f)) && !deleted.contains(&e.id))
            .cloned()
            .collect();
        for mut e in orphans {
            e.frame_id = None;
            self.doc.put(e);
        }
    }

    pub fn can_frame_selection(&self) -> bool {
        self.selected().iter().any(|e| !Self::is_frame(e))
    }

    /// ⌥⌘G: a frame around the selection (20 pt margin) that holds it.
    pub fn frame_selection(&mut self) {
        let sel: Vec<Element> = self.selected().into_iter().filter(|e| !Self::is_frame(e)).cloned().collect();
        let Some(b) = sel.iter().map(bounds).reduce(|a, b| a.union(b)) else { return };
        let b = b.inflate(20.0, 20.0);
        let style = Style { fill_style: FillStyle::None, ..self.style.clone() };
        let f = Element::new(Kind::Frame { name: self.next_frame_name() }, b, style, self.bottom_z());
        let id = f.id.clone();
        self.doc.begin("Frame Selection");
        self.doc.put(f);
        for mut e in sel {
            e.frame_id = Some(id.clone());
            self.doc.put(e);
        }
        self.commit();
        self.tool = Tool::Select;
        self.set_selection(vec![id]);
    }
}
