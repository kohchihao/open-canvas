//! Renders an `.ocanvas` file with vello on the GPU, as the live view does, into a PNG, to catch
//! GPU-only drawing bugs (export and snapshots use the CPU renderer).
//!
//! cargo run --release -p oc-render --example gpu_png -- in.ocanvas out.png <zoom>   (dark theme)
//! ONLY=<index> draws just that element.
use oc_model::{Scene as Model, exchange::SceneFile};
use oc_render::kurbo::{Affine, Rect};
use oc_render::{Renderer, Theme};
use std::collections::{HashMap, HashSet};
use vello::util::RenderContext;
use vello::wgpu;
use vello::{AaConfig, AaSupport, RenderParams, Renderer as VelloRenderer, RendererOptions, Scene};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = SceneFile::from_json(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let zoom: f64 = a[3].parse().unwrap();
    let mut els = f.elements; if let Ok(k) = std::env::var("ONLY") { let k: usize = k.parse().unwrap(); els = vec![els[k].clone()]; } let model = Model::from_elements(els);
    let (w, h) = (1408u32, 900u32);
    let mut ctx = RenderContext::new();
    let id = pollster::block_on(ctx.device(None)).unwrap();
    let dev = &ctx.devices[id];
    let mut renderer = VelloRenderer::new(&dev.device, RendererOptions { antialiasing_support: AaSupport::area_only(), num_init_threads: None, ..Default::default() }).unwrap();
    let tex = dev.device.create_texture(&wgpu::TextureDescriptor {
        label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        format: wgpu::TextureFormat::Rgba8Unorm, view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let b = model.bounds().unwrap();
    let xf = Affine::translate((w as f64 / 2.0, h as f64 / 2.0)) * Affine::scale(zoom) * Affine::translate((-b.center().x, -b.center().y));
    let mut frame = Scene::new();
    let mut r = Renderer::new();
    let vis = xf.inverse().transform_rect_bbox(Rect::new(0.0, 0.0, w as f64, h as f64));
    r.draw_scene(&mut frame, &model, xf, vis, Theme::Dark, &HashSet::new(), &HashMap::new());
    renderer.render_to_texture(&dev.device, &dev.queue, &frame, &view, &RenderParams { base_color: Theme::Dark.canvas(), width: w, height: h, antialiasing_method: AaConfig::Area }).unwrap();
    let bpr = w * 4;
    let buf = dev.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = dev.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: None } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
    dev.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    dev.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap().to_vec();
    let mut pm = vello_cpu::Pixmap::new(w as u16, h as u16);
    for (i, px) in pm.data_mut().iter_mut().enumerate() {
        *px = vello_cpu::color::PremulRgba8 { r: data[i * 4], g: data[i * 4 + 1], b: data[i * 4 + 2], a: 255 };
    }
    std::fs::write(&a[2], pm.into_png().unwrap()).unwrap();
}
