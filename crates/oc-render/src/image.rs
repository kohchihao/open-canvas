//! Decoded pictures for image elements, ready for both renderers.

use std::sync::Arc;

use vello::peniko::{Blob, ImageAlphaType, ImageData, ImageFormat, ImageSampler};

/// One decoded picture: RGBA8 with premultiplied alpha.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub data: ImageData,
    pub cpu: vello_cpu::Image,
}

impl Bitmap {
    /// `rgba` holds `width × height` premultiplied RGBA8 pixels, row by row.
    pub fn new(rgba: Vec<u8>, width: u32, height: u32) -> Option<Arc<Self>> {
        if width == 0 || height == 0 || width > u16::MAX as u32 || height > u16::MAX as u32 {
            return None;
        }
        if rgba.len() != width as usize * height as usize * 4 {
            return None;
        }
        let data = ImageData {
            data: Blob::new(Arc::new(rgba)),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width,
            height,
        };
        let cpu = vello_cpu::Image { image: vello_cpu::ImageSource::from_peniko_image_data(&data), sampler: ImageSampler::default() };
        Some(Arc::new(Self { width, height, data, cpu }))
    }
}
