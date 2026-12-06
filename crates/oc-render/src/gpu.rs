//! Live rendering into a `CAMetalLayer` owned by the Swift view, through wgpu + vello.

use std::ffi::c_void;
use std::time::Instant;

use vello::util::{RenderContext, RenderSurface};
use vello::wgpu::{self, SurfaceTargetUnsafe};
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};
use vello::peniko::Color;

pub struct GpuCanvas {
    context: RenderContext,
    surface: RenderSurface<'static>,
    renderer: Renderer,
    pub adapter_name: String,
}

/// Timing of one presented frame, in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct GpuFrame {
    /// Acquiring the drawable (can block when the GPU or display is behind).
    pub acquire_ms: f64,
    /// Encoding and submitting the vello passes and the blit.
    pub submit_ms: f64,
    /// Waiting for the GPU to finish (only when `wait_for_gpu` is on).
    pub gpu_wait_ms: f64,
}

impl GpuCanvas {
    /// # Safety
    /// `layer` must point to a live `CAMetalLayer` that outlives this canvas.
    pub unsafe fn new(layer: *mut c_void, width: u32, height: u32) -> Result<Self, String> {
        let mut context = RenderContext::new();
        let surface = unsafe {
            context
                .instance
                .create_surface_unsafe(SurfaceTargetUnsafe::CoreAnimationLayer(layer))
        }
        .map_err(|e| format!("create surface: {e}"))?;
        let surface = pollster::block_on(context.create_render_surface(
            surface,
            width.max(1),
            height.max(1),
            wgpu::PresentMode::AutoVsync,
        ))
        .map_err(|e| format!("render surface: {e}"))?;
        let device = &context.devices[surface.dev_id];
        let adapter_name = device.adapter().get_info().name;
        let renderer = Renderer::new(
            &device.device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: None,
                pipeline_cache: None,
            },
        )
        .map_err(|e| format!("vello renderer: {e}"))?;
        Ok(Self {
            context,
            surface,
            renderer,
            adapter_name,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.surface.config.width, self.surface.config.height)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if self.size() != (width, height) {
            self.context.resize_surface(&mut self.surface, width, height);
        }
    }

    /// Renders `scene` (already in device pixels) and presents it.
    pub fn render(&mut self, scene: &Scene, background: Color, wait_for_gpu: bool) -> Result<GpuFrame, String> {
        let t0 = Instant::now();
        let texture = match self.surface.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.context.configure_surface(&self.surface);
                return Err("surface outdated; reconfigured".into());
            }
            wgpu::CurrentSurfaceTexture::Occluded => return Err("occluded".into()),
            other => return Err(format!("no drawable: {other:?}")),
        };
        let t1 = Instant::now();
        let device = &self.context.devices[self.surface.dev_id];
        let (width, height) = self.size();
        self.renderer
            .render_to_texture(
                &device.device,
                &device.queue,
                scene,
                &self.surface.target_view,
                &RenderParams {
                    base_color: background,
                    width,
                    height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|e| format!("vello render: {e}"))?;
        let tv = Instant::now();
        let mut encoder = device
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("blit") });
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.surface
            .blitter
            .copy(&device.device, &mut encoder, &self.surface.target_view, &view);
        let index = device.queue.submit([encoder.finish()]);
        let ts = Instant::now();
        device.queue.present(texture);
        let t2 = Instant::now();
        if std::env::var_os("OC_TRACE").is_some() {
            eprintln!(
                "[trace] acquire {:.2} vello {:.2} blit+submit {:.2} present {:.2} ms",
                (t1 - t0).as_secs_f64() * 1e3,
                (tv - t1).as_secs_f64() * 1e3,
                (ts - tv).as_secs_f64() * 1e3,
                (t2 - ts).as_secs_f64() * 1e3
            );
        }
        if wait_for_gpu {
            let _ = device.device.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            });
        }
        let t3 = Instant::now();
        Ok(GpuFrame {
            acquire_ms: (t1 - t0).as_secs_f64() * 1e3,
            submit_ms: (t2 - t1).as_secs_f64() * 1e3,
            gpu_wait_ms: (t3 - t2).as_secs_f64() * 1e3,
        })
    }
}
