// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's GPU: one wgpu device (Vulkan on Android), the window's surface, egui's renderer, and
//! the guests' streamed textures registered with it.

use std::sync::Arc;

use idroid_render::{PixelOrder, StreamTexture};
use winit::window::Window;

/// A guest picture's texture and its egui id.
pub struct Tex {
    pub stream: StreamTexture,
    pub id: Option<egui::TextureId>,
}

impl Tex {
    pub fn new(label: &'static str, order: PixelOrder) -> Tex {
        Tex { stream: StreamTexture::new(label, order), id: None }
    }
}

pub struct Gfx {
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
}

impl Gfx {
    pub fn new(window: Arc<Window>) -> Result<Gfx, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        if cfg!(target_os = "android") {
            desc.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
        }
        let instance = wgpu::Instance::new(desc);
        let size = window.inner_size();
        let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("idroid"),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let caps = surface.get_capabilities(&adapter);
        // egui draws in gamma space: a non-sRGB format.
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface does not fit the adapter")?;
        config.format = format;
        config.present_mode = wgpu::PresentMode::Fifo;
        surface.configure(&device, &config);
        let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        log::info!("wgpu: {:?}, surface {:?} {}x{}", adapter.get_info(), format, config.width, config.height);
        Ok(Gfx { surface, adapter, device, queue, config, renderer })
    }

    pub fn adapter_info(&self) -> wgpu::AdapterInfo {
        self.adapter.get_info()
    }

    pub fn max_texture_side(&self) -> usize {
        self.device.limits().max_texture_dimension_2d as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Uploads a picture and keeps its egui registration current.
    pub fn upload(&mut self, t: &mut Tex, width: u32, height: u32, pixels: &[u8], generation: u64) {
        let new = t.stream.upload(&self.device, &self.queue, width, height, pixels);
        t.stream.generation = generation;
        if new || t.id.is_none() {
            if let Some(view) = t.stream.view() {
                match t.id {
                    Some(id) => self.renderer.update_egui_texture_from_wgpu_texture(
                        &self.device,
                        view,
                        wgpu::FilterMode::Linear,
                        id,
                    ),
                    None => {
                        t.id = Some(self.renderer.register_native_texture(&self.device, view, wgpu::FilterMode::Linear))
                    }
                }
            }
        }
    }

    pub fn free(&mut self, t: Tex) {
        if let Some(id) = t.id {
            self.renderer.free_texture(&id);
        }
    }

    pub fn paint(&mut self, delta: &egui::TexturesDelta, prims: &[egui::ClippedPrimitive], ppp: f32) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            other => {
                log::debug!("surface: {:?}", std::mem::discriminant(&other));
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        for (id, deltas) in &delta.set {
            for d in deltas {
                self.renderer.update_texture(&self.device, &self.queue, *id, d);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let extra = self.renderer.update_buffers(&self.device, &self.queue, &mut enc, prims, &screen);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.renderer.render(&mut pass, prims, &screen);
        }
        self.queue.submit(extra.into_iter().chain(std::iter::once(enc.finish())));
        self.queue.present(frame);
        for id in &delta.free {
            self.renderer.free_texture(id);
        }
    }
}
