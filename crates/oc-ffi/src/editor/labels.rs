//! Box labels: a text grouped with a rectangle, ellipse or diamond (their innermost group holds
//! just the two), centred in it and wrapped to fit. Agents, Excalidraw import and typing into a
//! box make them; moving, resizing and deleting the box take the label along.

use oc_model::{Element, Kind, TextAlign};
use oc_render::text;

use super::Editor;

/// Room between a label and its box's outline.
pub const LABEL_PADDING: f64 = 10.0;

/// The widest a label's lines may be inside `b`.
pub fn label_wrap(b: &Element) -> f64 {
    let w = b.width.abs();
    let inner = match b.kind {
        // The widest band of an ellipse or diamond that leaves room above and below.
        Kind::Ellipse => w * 0.72,
        Kind::Diamond => w * 0.5,
        _ => w,
    };
    (inner - 2.0 * LABEL_PADDING).max(20.0)
}

/// Wraps `t` to fit in `b` and centres it there.
pub fn fit_label(b: &Element, t: &mut Element) {
    let w = label_wrap(b);
    if let Kind::Text { text, font_size, align, wrap } = &mut t.kind {
        *align = TextAlign::Center;
        *wrap = Some(w);
        let l = text::layout_wrapped(text, *font_size, TextAlign::Center, Some(w));
        t.width = l.width;
        t.height = l.height;
    }
    let c = b.center();
    t.x = c.x - t.width / 2.0;
    t.y = c.y - t.height / 2.0;
    t.angle = b.angle;
    t.frame_id = b.frame_id.clone();
}

/// Is `t` the label of `b`, among `members` (every live shape of `b`'s innermost group)?
fn pairs_as_label(b: &Element, t: &Element, members: usize) -> bool {
    members == 2
        && b.kind.is_box()
        && matches!(t.kind, Kind::Text { .. })
        && b.group_ids.first().is_some_and(|g| t.group_ids.first() == Some(g))
}

/// Box and label index pairs among `els` (each group checked within `els` only).
pub fn label_pairs(els: &[Element]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (bi, b) in els.iter().enumerate() {
        let Some(g) = b.group_ids.first() else { continue };
        let members: Vec<usize> = (0..els.len()).filter(|&i| els[i].group_ids.first() == Some(g)).collect();
        if let Some(&ti) = members.iter().find(|&&i| i != bi) {
            if pairs_as_label(b, &els[ti], members.len()) {
                out.push((bi, ti));
            }
        }
    }
    out
}

impl Editor {
    /// The label of the box `id`, if it has one.
    pub fn label_of(&self, id: &str) -> Option<&Element> {
        let b = self.doc.scene.get(id).filter(|e| !e.is_deleted)?;
        let g = b.group_ids.first()?;
        let members: Vec<&Element> = self.doc.scene.live().filter(|e| e.group_ids.first() == Some(g)).collect();
        let t = *members.iter().find(|e| e.id != b.id)?;
        pairs_as_label(b, t, members.len()).then_some(t)
    }

    /// The box whose label `id` is, if it is one.
    pub fn label_host(&self, id: &str) -> Option<&Element> {
        let t = self.doc.scene.get(id).filter(|e| !e.is_deleted && matches!(e.kind, Kind::Text { .. }))?;
        let g = t.group_ids.first()?;
        let b = self.doc.scene.live().find(|e| e.id != t.id && e.group_ids.first() == Some(g))?;
        (self.label_of(&b.id).map(|l| l.id.as_str()) == Some(id)).then_some(b)
    }

    /// `ids` and the labels of the boxes among them (a box is deleted with its label).
    pub fn with_labels(&self, mut ids: Vec<String>) -> Vec<String> {
        let labels: Vec<String> = ids.iter().filter_map(|id| self.label_of(id)).map(|t| t.id.clone()).collect();
        for l in labels {
            if !ids.contains(&l) {
                ids.push(l);
            }
        }
        ids
    }

    /// Re-fits the labels of these boxes (after they moved or changed size), in the open step.
    pub fn refit_labels(&mut self, boxes: &[String]) {
        for id in boxes {
            let (Some(b), Some(t)) = (self.doc.scene.get(id).cloned(), self.label_of(id).cloned()) else { continue };
            let mut t = t;
            fit_label(&b, &mut t);
            self.doc.put(t);
        }
    }
}
