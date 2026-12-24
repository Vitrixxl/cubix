//! The GPU without a window: a frame's triangles drawn into a picture, read back.
use egui_wgpu::{RenderState, RendererOptions, ScreenDescriptor, WgpuConfiguration, wgpu};
use image::RgbaImage;
use std::time::Instant;

pub struct Gpu {
    state: RenderState,
    target: Option<wgpu::Texture>,
}

impl Gpu {
    pub fn new() -> Self {
        // The integrated card, as the app itself takes on a desktop (host/src/main.rs).
        if std::env::var_os("WGPU_POWER_PREF").is_none() {
            // SAFETY: the bench's own threads are not started yet.
            unsafe {
                std::env::set_var("WGPU_BACKEND", "vulkan");
                std::env::set_var("WGPU_POWER_PREF", "low");
                std::env::set_var("VK_LOADER_DRIVERS_DISABLE", "*nvidia*");
            }
        }
        let config = WgpuConfiguration::default();
        let instance = pollster::block_on(config.wgpu_setup.new_instance());
        let state = pollster::block_on(RenderState::create(&config, &instance, None, RendererOptions::default())).expect("a GPU");
        Self { state, target: None }
    }

    pub fn name(&self) -> String { self.state.adapter.get_info().name }

    /// What egui drew its texts with, sent as it changes; answers how many bytes that was.
    pub fn textures(&mut self, delta: &mut egui::TexturesDelta) -> usize {
        let mut renderer = self.state.renderer.write();
        let mut bytes = 0;
        for (id, images) in delta.set.drain() {
            for image in images {
                bytes += image.image.width() * image.image.height() * 4;
                renderer.update_texture(&self.state.device, &self.state.queue, id, &image);
            }
        }
        for id in delta.free.drain() { renderer.free_texture(&id) }
        bytes
    }

    /// Draws a frame: the time the processor took to hand it over, then the time until the card was done with it (ms).
    pub fn draw(&mut self, primitives: &[egui::ClippedPrimitive], size: [u32; 2], scale: f32) -> [f64; 2] {
        let begun = Instant::now();
        let RenderState { device, queue, renderer, target_format, .. } = &self.state;
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        if self.target.as_ref().is_none_or(|t| t.size() != extent) {
            self.target = Some(device.create_texture(&wgpu::TextureDescriptor { label: None, size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: *target_format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] }));
        }
        let view = self.target.as_ref().unwrap().create_view(&Default::default());
        let screen = ScreenDescriptor { size_in_pixels: size, pixels_per_point: scale };
        let mut encoder = device.create_command_encoder(&Default::default());
        let more = renderer.write().update_buffers(device, queue, &mut encoder, primitives, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store }, depth_slice: None })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.read().render(&mut pass.forget_lifetime(), primitives, &screen);
        }
        queue.submit(more.into_iter().chain([encoder.finish()]));
        let handed = begun.elapsed().as_secs_f64() * 1000.0;
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        [handed, begun.elapsed().as_secs_f64() * 1000.0 - handed]
    }

    /// The last frame drawn.
    pub fn picture(&self) -> RgbaImage {
        let RenderState { device, queue, .. } = &self.state;
        let target = self.target.as_ref().expect("a frame was drawn");
        let (w, h) = (target.width(), target.height());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, target.size());
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("the picture is read"));
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let mapped = slice.get_mapped_range().expect("the picture is read");
        let mut out = RgbaImage::new(w, h);
        for (y, line) in mapped.chunks(row as usize).take(h as usize).enumerate() {
            let at = y * w as usize * 4;
            out.as_mut()[at..at + w as usize * 4].copy_from_slice(&line[..w as usize * 4]);
        }
        out
    }
}
