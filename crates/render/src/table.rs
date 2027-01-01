//! Arrays for shaders, kept in textures. WebGL 2 has no storage buffers, and reading a texture texel by texel
//! is as fast elsewhere. An array fills rows of at most [`ROW`] texels, and a small one is just as wide as it
//! needs to be. The shader finds texel `i` at `(i % width, i / width)`; see `cell` in shader.wgsl.

use crate::Gpu;

pub const ROW: u32 = 1024;

pub struct Table {
    pub view: wgpu::TextureView,
    tex: wgpu::Texture,
    format: wgpu::TextureFormat,
}

impl Table {
    /// Room for `texels`, at least one.
    pub fn new(d: &wgpu::Device, format: wgpu::TextureFormat, texels: u32) -> Table {
        let texels = texels.max(1);
        let width = texels.min(ROW);
        // What does not fit into the largest texture is left out; shaders read zeros there.
        let height = texels.div_ceil(width).min(d.limits().max_texture_dimension_2d);
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("table"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Table { view: tex.create_view(&Default::default()), tex, format }
    }

    /// Made for these bytes, and filled with them.
    pub fn with(g: &Gpu, format: wgpu::TextureFormat, data: &[u8]) -> Table {
        let t = Table::new(&g.device, format, (data.len() as u32).div_ceil(Self::texel(format)));
        t.fill(g, data);
        t
    }

    fn texel(format: wgpu::TextureFormat) -> u32 {
        format.block_copy_size(None).unwrap_or(4)
    }

    fn capacity(&self) -> u32 {
        self.tex.width() * self.tex.height()
    }

    /// Replaces the contents, growing or shrinking if needed. True if the texture is a new one, which bind
    /// groups must be made again for.
    pub fn write(&mut self, g: &Gpu, data: &[u8]) -> bool {
        let n = (data.len() as u32).div_ceil(Self::texel(self.format));
        let cap = self.capacity();
        // Full rows once it is larger than one; give memory back after a spike.
        let grow = n > cap;
        let shrink = cap > ROW * 64 && n * 8 < cap;
        if grow || shrink {
            let want = if n <= ROW { n } else { n.next_power_of_two().max(ROW) };
            *self = Table::new(&g.device, self.format, want);
        }
        self.fill(g, data);
        grow || shrink
    }

    fn fill(&self, g: &Gpu, data: &[u8]) {
        let (w, texel) = (self.tex.width(), Self::texel(self.format));
        let row = (w * texel) as usize;
        let rows = (data.len() / row).min(self.tex.height() as usize);
        let copy = |bytes: &[u8], y: u32, width: u32, height: u32| {
            if width == 0 || height == 0 {
                return;
            }
            g.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.tex, mip_level: 0, origin: wgpu::Origin3d { x: 0, y, z: 0 }, aspect: wgpu::TextureAspect::All },
                bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * texel), rows_per_image: None },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
        };
        copy(&data[..rows * row], 0, w, rows as u32);
        // The last row, if it is not full.
        let rest = &data[rows * row..];
        if rows < self.tex.height() as usize {
            copy(rest, rows as u32, rest.len() as u32 / texel, 1);
        }
    }
}

/// A binding for a table, read with `textureLoad`.
pub fn layout_entry(binding: u32, visibility: wgpu::ShaderStages, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

pub const FLOATS: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };
pub const UINTS: wgpu::TextureSampleType = wgpu::TextureSampleType::Uint;
