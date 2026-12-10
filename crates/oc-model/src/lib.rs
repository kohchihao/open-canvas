//! OpenCanvas scene model: what a canvas is, independent of drawing and storage.

pub mod connect;
pub mod element;
pub mod exchange;
pub mod geom;
pub mod history;
pub mod scene;
pub mod zindex;

pub use element::{ArrowType, Arrowhead, Binding, Corners, Element, FillStyle, Kind, Look, StrokeStyle, Style, TextAlign, VerticalAlign};
pub use history::{Change, Document, Transaction};
pub use kurbo;
pub use scene::Scene;

#[cfg(test)]
mod tests;
