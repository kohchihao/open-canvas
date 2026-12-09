//! Box labels: a text grouped with a rectangle, ellipse or diamond (their innermost group holds
//! just the two), centred in it and wrapped to fit. Agents, Excalidraw import and typing into a
//! box make them; moving, resizing and deleting the box take the label along.

use oc_model::kurbo::Rect;
use oc_model::{Element, Kind, TextAlign, VerticalAlign};
use oc_render::text;

use super::Editor;

/// Room between a label and its box's outline.
pub const LABEL_PADDING: f64 = 5.0;

/// Where a label may sit inside `b` (unrotated), as Excalidraw lays it out (`getContainerCoords`,
/// `getBoundTextMaxWidth`, `getBoundTextMaxHeight`): the padded box, the rectangle inscribed in
/// an ellipse, or the middle half of a diamond.
pub fn label_area(b: &Element) -> Rect {
    let (w, h) = (b.width.abs(), b.height.abs());
    let x = b.x.min(b.x + b.width);
    let y = b.y.min(b.y + b.height);
    let p = LABEL_PADDING;
    let s = std::f64::consts::SQRT_2;
    let (ox, oy, mw, mh) = match b.kind {
        Kind::Ellipse => (p + w / 2.0 * (1.0 - s / 2.0), p + h / 2.0 * (1.0 - s / 2.0), (w / 2.0 * s).round() - 2.0 * p, (h / 2.0 * s).round() - 2.0 * p),
        Kind::Diamond => (p + w / 4.0, p + h / 4.0, (w / 2.0).round() - 2.0 * p, (h / 2.0).round() - 2.0 * p),
        _ => (p, p, w - 2.0 * p, h - 2.0 * p),
    };
    Rect::new(x + ox, y + oy, x + ox + mw.max(0.0), y + oy + mh.max(0.0))
}

/// The widest a label's lines may be inside `b`.
pub fn label_wrap(b: &Element) -> f64 {
    label_area(b).width().max(20.0)
}

/// Wraps `t` to fit in `b` and places it there by its alignment (Excalidraw's
/// `computeBoundTextPosition`): left, centre or right, and top, middle or bottom.
pub fn fit_label(b: &Element, t: &mut Element) {
    let w = label_wrap(b);
    let (mut h_align, mut v_align) = (TextAlign::Center, VerticalAlign::Middle);
    if let Kind::Text { text, font_size, align, wrap, valign } = &mut t.kind {
        *wrap = Some(w);
        let l = text::layout_wrapped(text, *font_size, *align, Some(w));
        t.width = l.width;
        t.height = l.height;
        (h_align, v_align) = (*align, *valign);
    }
    let area = label_area(b);
    t.x = match h_align {
        TextAlign::Left => area.x0,
        TextAlign::Center => area.x0 + (area.width() - t.width) / 2.0,
        TextAlign::Right => area.x0 + area.width() - t.width,
    };
    t.y = match v_align {
        VerticalAlign::Top => area.y0,
        VerticalAlign::Middle => area.y0 + (area.height() - t.height) / 2.0,
        VerticalAlign::Bottom => area.y0 + area.height() - t.height,
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::Style;

    fn shape(kind: Kind, w: f64, h: f64) -> Element {
        Element::new(kind, Rect::new(100.0, 200.0, 100.0 + w, 200.0 + h), Style::default(), "a0".into())
    }

    fn label(align: TextAlign, valign: VerticalAlign) -> Element {
        let kind = Kind::Text { text: "Hi".into(), font_size: 20.0, align, wrap: None, valign };
        Element::new(kind, Rect::new(0.0, 0.0, 10.0, 10.0), Style::default(), "a1".into())
    }

    #[test]
    fn label_areas_are_excalidraws() {
        // Rectangle: padded by 5. Ellipse: the inscribed rectangle. Diamond: the middle half.
        assert_eq!(label_area(&shape(Kind::Rectangle, 200.0, 100.0)), Rect::new(105.0, 205.0, 295.0, 295.0));
        assert_eq!(label_wrap(&shape(Kind::Ellipse, 200.0, 100.0)), (100.0 * 2f64.sqrt()).round() - 10.0);
        assert_eq!(label_area(&shape(Kind::Diamond, 200.0, 100.0)), Rect::new(155.0, 230.0, 245.0, 270.0));
    }

    #[test]
    fn labels_keep_their_alignment_in_the_box() {
        let b = shape(Kind::Rectangle, 200.0, 100.0);
        let mut t = label(TextAlign::Left, VerticalAlign::Top);
        fit_label(&b, &mut t);
        assert_eq!((t.x, t.y), (105.0, 205.0));
        let mut t = label(TextAlign::Right, VerticalAlign::Bottom);
        fit_label(&b, &mut t);
        assert!((t.x + t.width - 295.0).abs() < 1e-9 && (t.y + t.height - 295.0).abs() < 1e-9);
        let mut t = label(TextAlign::Center, VerticalAlign::Middle);
        fit_label(&b, &mut t);
        assert!((t.x + t.width / 2.0 - 200.0).abs() < 1e-9 && (t.y + t.height / 2.0 - 250.0).abs() < 1e-9);
    }
}
