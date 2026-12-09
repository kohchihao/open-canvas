//! Headless checks for the rendering spike:
//!   1. builds the 1k / 10k clean and sketchy rectangle scenes (geometry + vello encoding),
//!   2. renders them with vello on the GPU into an offscreen texture while "panning", waiting
//!      for the GPU every frame, and reports avg / p95 frame time,
//!   3. exports the same canvas to PNG with vello_cpu through the same `Painter` code, plus a
//!      sample of every kind and style in light and dark.
//!
//! cargo run --release -p oc-render --example headless [out_dir]

use std::time::Instant;

use std::collections::{HashMap, HashSet};

use oc_model::{Element, FillStyle, Kind, Look, Scene as Model, StrokeStyle, Style, TextAlign, zindex};
use oc_render::kurbo::{Affine, Rect, Vec2};
use oc_render::{Renderer, Theme, theme};
use vello::util::RenderContext;
use vello::wgpu;
use vello::{AaConfig, AaSupport, RenderParams, Renderer as VelloRenderer, RendererOptions, Scene};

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
    let mut renderer = VelloRenderer::new(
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

    for (look, count) in [(Look::Clean, 1_000usize), (Look::Clean, 10_000), (Look::Sketchy, 1_000), (Look::Sketchy, 10_000)] {
        let model = Model::from_elements(oc_render::random_rects(count, 42, look, None));
        let mut r = Renderer::new();
        let t = Instant::now();
        let mut world = Scene::new();
        r.draw_all(&mut world, &model, Affine::IDENTITY, Theme::Light);
        let first_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let mut world = Scene::new();
        r.draw_all(&mut world, &model, Affine::IDENTITY, Theme::Light);
        let enc_ms = t.elapsed().as_secs_f64() * 1e3;
        println!("\n{count} {look:?} shapes: geometry + encode {first_ms:.0} ms, re-encode from cache {enc_ms:.1} ms");

        // Two views: everything visible (zoomed out to fit, cached world scene) and 100 % (culled).
        let bounds = model.bounds().unwrap();
        let fit = (1440.0 / bounds.width()).min(900.0 / bounds.height());
        let none = HashSet::new();
        let no_alpha = HashMap::new();
        for (label, zoom) in [("fit (all visible)", fit), ("100% zoom", 1.0)] {
            let mut frame = Scene::new();
            let mut cpu = Vec::new();
            let mut total = Vec::new();
            let mut stats = Default::default();
            for i in 0..240 {
                if let Some(ms) = pace {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                let t0 = Instant::now();
                let pan = Vec2::new(720.0 - bounds.center().x * zoom + (i as f64 * 0.05).sin() * 200.0,
                                    450.0 - bounds.center().y * zoom + (i as f64 * 0.03).cos() * 150.0);
                let xf = Affine::scale(2.0) * Affine::translate(pan) * Affine::scale(zoom);
                let viewport = Rect::new(0.0, 0.0, W as f64, H as f64);
                frame.reset();
                let dots = theme::dot_grid(xf, viewport, zoom, 2.0);
                oc_render::Painter::fill(&mut frame, Affine::IDENTITY, &dots, Theme::Light.dot());
                let visible = xf.inverse().transform_rect_bbox(viewport);
                stats = r.draw_scene(&mut frame, &model, xf, visible, Theme::Light, &none, &no_alpha);
                renderer
                    .render_to_texture(&dev.device, &dev.queue, &frame, &view, &RenderParams {
                        base_color: Theme::Light.canvas(), width: W, height: H, antialiasing_method: AaConfig::Area,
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
                "  pan @ {label:18} {W}x{H}: frame avg {avg:.2} ms, p95 {:.2} ms  (cpu part avg {cavg:.2} ms, p95 {:.2} ms; {} visible, {})",
                pct(&mut total, 0.95),
                pct(&mut cpu, 0.95),
                stats.visible,
                if stats.drew_world { "world scene" } else { "culled" }
            );
        }

        let t = Instant::now();
        let out = oc_render::export::render_png(&model, &mut r, 0.5, 20.0, Theme::Light).unwrap();
        let path = format!("{out_dir}/opencanvas-{}k-{}.png", count / 1000, format!("{look:?}").to_lowercase());
        std::fs::write(&path, &out.png).unwrap();
        println!("  vello_cpu export: {}x{} px in {:.0} ms -> {path}", out.width, out.height, t.elapsed().as_secs_f64() * 1e3);
    }

    // Every kind in every look, fill and stroke style, light and dark, to eyeball quality.
    let model = Model::from_elements(sample());
    for theme in [Theme::Light, Theme::Dark] {
        let out = oc_render::export::render_png(&model, &mut Renderer::new(), 2.0, 20.0, theme).unwrap();
        let path = format!("{out_dir}/opencanvas-sample-{}.png", format!("{theme:?}").to_lowercase());
        std::fs::write(&path, &out.png).unwrap();
        println!("\nsample export: {}x{} px -> {path}", out.width, out.height);
    }
}

fn sample() -> Vec<Element> {
    let mut out = Vec::new();
    let mut z = None::<String>;
    let mut push = |kind: Kind, r: Rect, style: Style, out: &mut Vec<Element>| {
        let key = zindex::key_between(z.as_deref(), None);
        z = Some(key.clone());
        out.push(Element::new(kind, r, style, key));
    };
    let fills = [FillStyle::None, FillStyle::Hachure, FillStyle::CrossHatch, FillStyle::Solid];
    let fill_colors = ["#e9ebfb", "#f6e2a4", "#d4ecdd", "#f4d8e6"];
    let strokes = ["#1f1f21", "#5a63d8", "#c2600f", "#2f8a5f", "#b0417a"];
    for (row, look) in [Look::Clean, Look::Sketchy].into_iter().enumerate() {
        let y = row as f64 * 420.0;
        for (i, fill_style) in fills.into_iter().enumerate() {
            let x = i as f64 * 180.0;
            let base = Style {
                look,
                fill_style,
                fill: fill_colors[i].into(),
                stroke: strokes[i].into(),
                stroke_style: [StrokeStyle::Solid, StrokeStyle::Dashed, StrokeStyle::Dotted, StrokeStyle::Solid][i],
                seed: 11 + i as u64,
                ..Style::default()
            };
            push(Kind::Rectangle, Rect::new(x, y, x + 140.0, y + 90.0), base.clone(), &mut out);
            push(Kind::Ellipse, Rect::new(x, y + 110.0, x + 140.0, y + 200.0), base.clone(), &mut out);
            push(Kind::Diamond, Rect::new(x, y + 220.0, x + 140.0, y + 310.0), base.clone(), &mut out);
            let line = if i % 2 == 0 { Kind::Arrow { points: vec![[x, y + 330.0], [x + 140.0, y + 390.0]] } } else { Kind::Line { points: vec![[x, y + 390.0], [x + 140.0, y + 330.0]] } };
            push(line, Rect::ZERO, base.clone(), &mut out);
        }
        let x = 4.0 * 180.0;
        let pts: Vec<[f64; 3]> = (0..120)
            .map(|i| {
                let t = i as f64 / 119.0;
                [x + t * 260.0, y + 60.0 + (t * 12.0).sin() * 40.0, 0.3 + 0.7 * (t * std::f64::consts::PI).sin()]
            })
            .collect();
        push(Kind::Freedraw { points: pts, simulate_pressure: false }, Rect::ZERO, Style { stroke: "#5a63d8".into(), look, ..Style::default() }, &mut out);
        let mut rotated = Element::new(Kind::Rectangle, Rect::new(x + 40.0, y + 150.0, x + 200.0, y + 230.0), Style { look, opacity: 0.5, fill_style: FillStyle::Solid, ..Style::default() }, "z".into());
        rotated.angle = 0.3;
        out.push(rotated);
        push(
            Kind::Text { text: "Clean & Sketchy\nInter, parley".into(), font_size: 24.0, align: TextAlign::Center, wrap: None, valign: Default::default() },
            Rect::new(x, y + 270.0, x + 200.0, y + 330.0),
            Style::default(),
            &mut out,
        );
    }
    out
}
