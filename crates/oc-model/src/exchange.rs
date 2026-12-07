//! The `.ocanvas` file: a canvas's elements plus the pictures they use, as JSON. The same text
//! rides inside exported PNGs (an iTXt chunk) so they reopen editable.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Element;

pub const KIND: &str = "opencanvas";
pub const VERSION: u32 = 1;
/// The PNG iTXt keyword the scene is stored under.
pub const PNG_KEYWORD: &str = "application/vnd.opencanvas+json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileEntry {
    pub mime: String,
    /// The file's bytes, base64.
    pub data: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SceneFile {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    #[serde(default)]
    pub source: String,
    pub elements: Vec<Element>,
    #[serde(default)]
    pub files: BTreeMap<String, FileEntry>,
}

impl SceneFile {
    /// Live elements only, with the files they use (`file` looks up a file's mime and bytes).
    pub fn new(elements: Vec<Element>, mut file: impl FnMut(&str) -> Option<(String, Vec<u8>)>) -> Self {
        let elements: Vec<Element> = elements.into_iter().filter(|e| !e.is_deleted).collect();
        let mut files = BTreeMap::new();
        for e in &elements {
            if let crate::Kind::Image { file_id } = &e.kind {
                if !files.contains_key(file_id) {
                    if let Some((mime, data)) = file(file_id) {
                        files.insert(file_id.clone(), FileEntry { mime, data: base64_encode(&data) });
                    }
                }
            }
        }
        Self { kind: KIND.into(), version: VERSION, source: "OpenCanvas".into(), elements, files }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads an `.ocanvas` document; `None` when it is something else.
    pub fn from_json(text: &str) -> Option<Self> {
        let f: Self = serde_json::from_str(text).ok()?;
        (f.kind == KIND).then_some(f)
    }

    /// The pictures as (id, mime, bytes).
    pub fn decoded_files(&self) -> Vec<(String, String, Vec<u8>)> {
        self.files
            .iter()
            .filter_map(|(id, f)| Some((id.clone(), f.mime.clone(), base64_decode(&f.data)?)))
            .collect()
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes standard or URL-safe base64 (whitespace and padding ignored).
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Style};
    use kurbo::Rect;

    #[test]
    fn base64_round_trips() {
        for n in 0..20 {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
    }

    #[test]
    fn scene_files_carry_elements_and_their_pictures() {
        let a = Element::new(Kind::Rectangle, Rect::new(0.0, 0.0, 10.0, 10.0), Style::default(), "a0".into());
        let mut gone = a.clone();
        gone.id = "gone".into();
        gone.is_deleted = true;
        let img = Element::new(Kind::Image { file_id: "f1".into() }, Rect::new(0.0, 0.0, 10.0, 10.0), Style::default(), "a1".into());
        let f = SceneFile::new(vec![a.clone(), gone, img], |id| (id == "f1").then(|| ("image/png".into(), vec![1, 2, 3])));
        assert_eq!(f.elements.len(), 2);
        let back = SceneFile::from_json(&f.to_json()).unwrap();
        assert_eq!(back, f);
        assert_eq!(back.decoded_files(), vec![("f1".into(), "image/png".into(), vec![1, 2, 3])]);
        assert!(SceneFile::from_json("{\"type\":\"excalidraw\",\"version\":2,\"elements\":[]}").is_none());
    }
}
