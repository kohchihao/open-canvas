//! Headless checks for the rendering spike:
//!   1. builds the 1k / 10k rough-rectangle benchmark scenes (rough generation + vello encoding),
//!   2. renders them with vello on the GPU into an offscreen texture while "panning", waiting
//!      for the GPU every frame, and reports avg / p95 frame time,
//!   3. exports the same document to PNG with vello_cpu through the same `Painter` code.
//!
//! cargo run --release -p oc-render --example headless [out_dir]

use std::time::Instant;

use oc_render::kurbo::{Affine, Vec2};
use oc_render::{Color, Document, Element, Shape, StrokePoint};
use vello::util::RenderContext;
use vello::wgpu;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};

const W: u32 = 2880; // a 1440x900 pt window at 2x
const H: u32 = 1800;

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() as f64 * p).ceil() as usize).saturating_sub(1)]
}

fn main() {
    let out_dir = std::env::args().nth(1).unwrap_or_else(|| "/tmp".into());
    // OC_PACE_MS=13 sleeps between frames like a 75 Hz display link, so clocks stay low as in the app.
    let pace = std::env::var("OC_PACE_MS").ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(ms) = pace {
        println!("pacing frames {ms} ms apart");
    }

    let mut ctx = RenderContext::new();
    let dev_id = pollster::block_on(ctx.device(None)).expect("no GPU device");
    let dev = &ctx.devices[dev_id];
    println!("adapter: {}", dev.adapter().get_info().name);
    let t = Instant::now();
    let mut renderer = Renderer::new(
        &dev.device,
        RendererOptions { antialiasing_support: AaSupport::area_only(), num_init_threads: None, ..Default::default() },
    )
    .unwrap();
    println!("vello renderer init: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let target = dev.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        format: wgpu::TextureFormat::Rgba8Unorm,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());

    for &count in &[1_000usize, 10_000] {
        let t = Instant::now();
        let doc = Document { elements: oc_render::random_rects(count, 42, 1) };
        let gen_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let mut world = Scene::new();
        doc.draw(&mut world, Affine::IDENTITY, None);
        let enc_ms = t.elapsed().as_secs_f64() * 1e3;
        println!(
            "\n{count} elements ({} prims): rough geometry {gen_ms:.0} ms, world scene encode {enc_ms:.1} ms",
            doc.prim_count()
        );

        // Two views: everything visible (zoomed out to fit) and 100% zoom.
        let bounds = doc.bounds().unwrap();
        let fit = (1440.0 / bounds.width()).min(900.0 / bounds.height());
        for (label, zoom) in [("fit (all visible)", fit), ("100% zoom", 1.0)] {
            let mut frame = Scene::new();
            let mut cpu = Vec::new();
            let mut total = Vec::new();
            for i in 0..240 {
                if let Some(ms) = pace {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                let t0 = Instant::now();
                let pan = Vec2::new(720.0 - bounds.center().x * zoom + (i as f64 * 0.05).sin() * 200.0,
                                    450.0 - bounds.center().y * zoom + (i as f64 * 0.03).cos() * 150.0);
                let xf = Affine::scale(2.0) * Affine::translate(pan) * Affine::scale(zoom);
                frame.reset();
                frame.append(&world, Some(xf));
                renderer
                    .render_to_texture(&dev.device, &dev.queue, &frame, &view, &RenderParams {
                        base_color: Color::WHITE, width: W, height: H, antialiasing_method: AaConfig::Area,
                    })
                    .unwrap();
                let c = t0.elapsed().as_secs_f64() * 1e3;
                dev.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
                if i >= 20 {
                    cpu.push(c);
                    total.push(t0.elapsed().as_secs_f64() * 1e3);
                }
            }
            let avg = total.iter().sum::<f64>() / total.len() as f64;
            let cavg = cpu.iter().sum::<f64>() / cpu.len() as f64;
            println!(
                "  pan @ {label:18} {W}x{H}: frame avg {avg:.2} ms, p95 {:.2} ms  (cpu part avg {cavg:.2} ms, p95 {:.2} ms)",
                pct(&mut total, 0.95),
                pct(&mut cpu, 0.95)
            );
        }

        let t = Instant::now();
        let out = oc_render::export::render_png(&doc, 0.5, 20.0, Color::WHITE).unwrap();
        let path = format!("{out_dir}/opencanvas-{}k.png", count / 1000);
        std::fs::write(&path, &out.png).unwrap();
        println!("  vello_cpu export: {}x{} px in {:.0} ms -> {path}", out.width, out.height, t.elapsed().as_secs_f64() * 1e3);
    }

    // A small mixed scene (rough rects + pen strokes) at 2x, to eyeball quality.
    let mut doc = Document { elements: oc_render::random_rects(12, 7, 1) };
    for k in 0..4 {
        let pts: Vec<StrokePoint> = (0..120)
            .map(|i| {
                let t = i as f64 / 119.0;
                StrokePoint {
                    x: -600.0 + t * 1200.0,
                    y: -150.0 + k as f64 * 100.0 + (t * 12.0).sin() * 40.0,
                    pressure: (0.3 + 0.7 * (t * std::f64::consts::PI).sin()) as f32,
                }
            })
            .collect();
        doc.elements.push(Element::new(100 + k, Shape::Freehand { points: pts, size: 6.0, simulate_pressure: k % 2 == 1 }, Color::from_rgb8(0x19, 0x71, 0xc2), 6.0));
    }
    let out = oc_render::export::render_png(&doc, 2.0, 20.0, Color::WHITE).unwrap();
    let path = format!("{out_dir}/opencanvas-sample.png");
    std::fs::write(&path, &out.png).unwrap();
    println!("\nsample export: {}x{} px -> {path}", out.width, out.height);
}
