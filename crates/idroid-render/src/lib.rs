// SPDX-License-Identifier: GPL-3.0-or-later

//! Guest pictures on the GPU. Each guest screen (the iOS panel, the Mac's display, a Wayland
//! window's layers) is a [`StreamTexture`]: a wgpu texture that is reallocated only when the
//! picture's size changes and otherwise rewritten in place with `Queue::write_texture`, so a
//! frame costs one upload and no CPU format conversion (RGBA and BGRA are both sampled natively).

/// Pixel order of the frames a source sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelOrder {
    Rgba,
    Bgra,
}

impl PixelOrder {
    pub fn format(self) -> wgpu::TextureFormat {
        match self {
            PixelOrder::Rgba => wgpu::TextureFormat::Rgba8Unorm,
            PixelOrder::Bgra => wgpu::TextureFormat::Bgra8Unorm,
        }
    }
}

pub struct StreamTexture {
    label: &'static str,
    order: PixelOrder,
    texture: Option<wgpu::Texture>,
    view: Option<wgpu::TextureView>,
    size: (u32, u32),
    /// The source's generation of the picture last uploaded.
    pub generation: u64,
    /// Bumped whenever the texture is reallocated (its view changes).
    pub realloc: u64,
}

impl StreamTexture {
    pub fn new(label: &'static str, order: PixelOrder) -> Self {
        StreamTexture { label, order, texture: None, view: None, size: (0, 0), generation: 0, realloc: 0 }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.view.as_ref()
    }

    /// Uploads a tightly packed `width * height * 4` picture. Returns true if the texture was
    /// (re)allocated, so its view must be registered again.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> bool {
        if width == 0 || height == 0 || pixels.len() < (width as usize * height as usize * 4) {
            return false;
        }
        let max = device.limits().max_texture_dimension_2d;
        if width > max || height > max {
            log::warn!("{}: a {width}x{height} picture is larger than the GPU's {max}", self.label);
            return false;
        }
        let mut new = false;
        if self.texture.is_none() || self.size != (width, height) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(self.label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.order.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
            self.texture = Some(texture);
            self.size = (width, height);
            self.realloc += 1;
            new = true;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: self.texture.as_ref().unwrap(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels[..width as usize * height as usize * 4],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        new
    }
}

/// Where a `src_w x src_h` picture goes inside a `dst_w x dst_h` area, scaled to fit with its
/// aspect kept and centred: (x, y, width, height).
pub fn fit(src_w: f32, src_h: f32, dst_w: f32, dst_h: f32) -> (f32, f32, f32, f32) {
    if src_w <= 0.0 || src_h <= 0.0 {
        return (0.0, 0.0, dst_w, dst_h);
    }
    let s = (dst_w / src_w).min(dst_h / src_h);
    let (w, h) = (src_w * s, src_h * s);
    ((dst_w - w) / 2.0, (dst_h - h) / 2.0, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect() {
        assert_eq!(fit(100.0, 200.0, 400.0, 400.0), (100.0, 0.0, 200.0, 400.0));
        assert_eq!(fit(200.0, 100.0, 400.0, 400.0), (0.0, 100.0, 400.0, 200.0));
        assert_eq!(fit(0.0, 0.0, 10.0, 20.0), (0.0, 0.0, 10.0, 20.0));
    }

    #[test]
    fn formats() {
        assert_eq!(PixelOrder::Bgra.format(), wgpu::TextureFormat::Bgra8Unorm);
        assert_eq!(PixelOrder::Rgba.format(), wgpu::TextureFormat::Rgba8Unorm);
    }
}
