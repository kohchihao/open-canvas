//! The tools agents can call: names, descriptions and JSON schemas. The MCP server lists these;
//! the app implements one socket method per tool with the same name.

use serde_json::{Value, json};

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// Changes a canvas (MCP `readOnlyHint` false).
    pub writes: bool,
}

fn canvas_id() -> Value {
    json!({"type": "string", "description": "Canvas id (from list_canvases). Default: the canvas open in the window."})
}

fn style_props() -> Value {
    json!({
        "stroke": {"type": "string", "description": "Outline / text colour, #rrggbb. Default #1f1f21 (ink)."},
        "fill": {"type": "string", "description": "Fill colour, #rrggbb. Setting it without fill_style fills solid."},
        "fill_style": {"type": "string", "enum": ["none", "solid", "hachure", "cross_hatch"]},
        "stroke_width": {"type": "number", "description": "1 thin, 2 regular (default), 4 bold."},
        "stroke_style": {"type": "string", "enum": ["solid", "dashed", "dotted"]},
        "look": {"type": "string", "enum": ["clean", "sketchy"], "description": "Clean lines or hand-drawn."},
        "opacity": {"type": "number", "minimum": 0, "maximum": 1},
        "corners": {"type": "string", "enum": ["round", "sharp"], "description": "Rectangles and diamonds."}
    })
}

fn end_schema() -> Value {
    json!({
        "description": "Attach this end to a shape: its id, or the ref of a shape added in the same call. The end sits on the shape's outline and follows it.",
        "oneOf": [
            {"type": "string"},
            {"type": "object", "properties": {"id": {"type": "string"}, "ref": {"type": "string"}}}
        ]
    })
}

fn element_spec() -> Value {
    let mut props = json!({
        "type": {"type": "string", "enum": ["rectangle", "ellipse", "diamond", "text", "sticky", "frame", "line", "arrow"]},
        "ref": {"type": "string", "description": "A name for this shape within the call, for arrows' start/end."},
        "x": {"type": "number", "description": "Left edge in canvas units (1 = 1 pt at 100 %). The grid is 20."},
        "y": {"type": "number", "description": "Top edge."},
        "width": {"type": "number", "description": "Default 160 (boxes), 200 (sticky), 400 (frame)."},
        "height": {"type": "number", "description": "Default 80 (boxes), 200 (sticky), 300 (frame)."},
        "angle": {"type": "number", "description": "Rotation in radians, clockwise."},
        "text": {"type": "string", "description": "Text of a text or sticky note."},
        "label": {"type": "string", "description": "Rectangle, ellipse, diamond: text centred in the shape and wrapped to fit it; it moves, resizes and is deleted with the shape."},
        "font_size": {"type": "number", "description": "Text size; default 20 (text), 14 (a box's label), 13 (sticky)."},
        "align": {"type": "string", "enum": ["left", "center", "right"]},
        "name": {"type": "string", "description": "Frame title."},
        "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                   "description": "Line or arrow points [[x,y],…] in canvas units; at least 2. Not needed when start and end are given."},
        "start": end_schema(),
        "end": end_schema(),
        "arrow_type": {"type": "string", "enum": ["straight", "elbow"], "description": "Elbow: right-angled route between bound shapes."},
        "arrowheads": {"type": "string", "enum": ["end", "both", "start", "none"], "description": "Arrows: which ends have a head; at the end by default."},
        "locked": {"type": "boolean"}
    });
    props.as_object_mut().unwrap().extend(style_props().as_object().unwrap().clone());
    json!({"type": "object", "properties": props, "required": ["type"]})
}

fn update_spec() -> Value {
    let mut props = element_spec()["properties"].as_object().unwrap().clone();
    props.remove("type");
    props.remove("ref");
    props.insert("id".into(), json!({"type": "string"}));
    props.insert(
        "label".into(),
        json!({"type": ["string", "null"], "description": "Rectangle, ellipse, diamond: sets, changes or (null or \"\") removes the shape's label."}),
    );
    json!({"type": "object", "properties": props, "required": ["id"]})
}

pub fn all() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_spaces",
            description: "Lists the Spaces (groups of canvases) in the OpenCanvas library, and which one is open.",
            schema: json!({"type": "object", "properties": {}}),
            writes: false,
        },
        Tool {
            name: "list_canvases",
            description: "Lists canvases with their id, name, Space and last change; `open` marks the one the window shows.",
            schema: json!({"type": "object", "properties": {"space_id": {"type": "string", "description": "Only this Space. Default: all."}}}),
            writes: false,
        },
        Tool {
            name: "create_canvas",
            description: "Creates an empty canvas and opens it in the window. Returns its id.",
            schema: json!({"type": "object", "properties": {
                "name": {"type": "string"},
                "space_id": {"type": "string", "description": "Default: the open Space."}
            }, "required": ["name"]}),
            writes: true,
        },
        Tool {
            name: "open_canvas",
            description: "Shows a canvas in the OpenCanvas window.",
            schema: json!({"type": "object", "properties": {"canvas_id": {"type": "string"}}, "required": ["canvas_id"]}),
            writes: true,
        },
        Tool {
            name: "get_canvas",
            description: "Returns a canvas's shapes as compact JSON (defaults left out): id, type, x, y, width, height, text, style, points and bindings of arrows, groups, frames. A box's label comes as its `label` (and `label_id`), not as a separate text. Coordinates are canvas units; y grows downwards.",
            schema: json!({"type": "object", "properties": {"canvas_id": canvas_id()}}),
            writes: false,
        },
        Tool {
            name: "get_selection",
            description: "Returns the shapes the person has selected in the open canvas.",
            schema: json!({"type": "object", "properties": {}}),
            writes: false,
        },
        Tool {
            name: "add_elements",
            description: "Adds shapes to a canvas as one undo step (the person can undo it with ⌘Z). Boxes can carry a centred `label`. Connect shapes with arrows whose `start`/`end` name a shape id or a `ref` from this call; elbow arrows route at right angles. Returns the new ids, by ref where given. Lay shapes out on the 20-unit grid with gaps of 40 or more.",
            schema: json!({"type": "object", "properties": {
                "canvas_id": canvas_id(),
                "elements": {"type": "array", "items": element_spec(), "minItems": 1, "maxItems": 2000}
            }, "required": ["elements"]}),
            writes: true,
        },
        Tool {
            name: "update_elements",
            description: "Changes shapes by id, as one undo step: position, size, text, a box's `label`, style, frame name, points, arrowheads, arrow type, lock. Arrows bound to moved shapes follow; labels re-fit their box.",
            schema: json!({"type": "object", "properties": {
                "canvas_id": canvas_id(),
                "updates": {"type": "array", "items": update_spec(), "minItems": 1, "maxItems": 2000}
            }, "required": ["updates"]}),
            writes: true,
        },
        Tool {
            name: "delete_elements",
            description: "Deletes shapes by id, as one undo step; a box goes with its label. Arrows attached to them stay, unattached.",
            schema: json!({"type": "object", "properties": {
                "canvas_id": canvas_id(),
                "ids": {"type": "array", "items": {"type": "string"}, "minItems": 1}
            }, "required": ["ids"]}),
            writes: true,
        },
        Tool {
            name: "snapshot_png",
            description: "Renders a canvas (or some shapes, or the selection) to a PNG image, to look at the result.",
            schema: json!({"type": "object", "properties": {
                "canvas_id": canvas_id(),
                "ids": {"type": "array", "items": {"type": "string"}, "description": "Only these shapes."},
                "selection": {"type": "boolean", "description": "Only the person's selection (open canvas)."},
                "scale": {"type": "number", "minimum": 0.25, "maximum": 4, "description": "Default 1."},
                "dark": {"type": "boolean"}
            }}),
            writes: false,
        },
        Tool {
            name: "import_excalidraw",
            description: "Adds the shapes of an Excalidraw scene (the JSON of a .excalidraw file or Excalidraw clipboard) to a canvas, as one undo step, keeping their positions.",
            schema: json!({"type": "object", "properties": {
                "canvas_id": canvas_id(),
                "scene": {"description": "The scene: a JSON object or a string of JSON."}
            }, "required": ["scene"]}),
            writes: true,
        },
        Tool {
            name: "export_excalidraw",
            description: "Returns a canvas (or some shapes) as .excalidraw JSON.",
            schema: json!({"type": "object", "properties": {
                "canvas_id": canvas_id(),
                "ids": {"type": "array", "items": {"type": "string"}}
            }}),
            writes: false,
        },
    ]
}

pub fn find(name: &str) -> Option<Tool> {
    all().into_iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn tools_have_object_schemas_and_unique_names() {
        let tools = super::all();
        let mut names: Vec<&str> = tools.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), tools.len());
        for t in &tools {
            assert_eq!(t.schema["type"], "object", "{}", t.name);
            assert!(!t.description.is_empty());
        }
        assert!(super::find("add_elements").unwrap().writes);
    }
}
