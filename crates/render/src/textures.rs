use crate::Gpu;
use dumb_engine::*;
use std::collections::HashMap;

/// High bits separate keys that are not asset paths.
pub const EMBEDDED: u32 = 1 << 31;
pub const PANEL: u32 = 1 << 30;

pub struct Textures {
    pub layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::BindGroup,
    map: HashMap<u32, wgpu::BindGroup>,
}

impl Textures {
    pub fn new(g: &Gpu) -> Self {
        let layout = g.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = g.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // Keeps floors sharp, which are seen at a slant.
            anisotropy_clamp: 4,
            ..Default::default()
        });
        let view = upload(g, 1, 1, vec![255; 4]);
        let white = bind(g, &layout, &sampler, &view);
        Textures { layout, sampler, white, map: HashMap::new() }
    }

    /// Missing textures draw as white.
    pub fn get(&self, id: u32) -> &wgpu::BindGroup {
        self.map.get(&id).unwrap_or(&self.white)
    }
    pub fn remove(&mut self, id: u32) {
        self.map.remove(&id);
        self.map.remove(&(id | EMBEDDED));
    }
    pub fn insert_view(&mut self, g: &Gpu, id: u32, view: &wgpu::TextureView) {
        self.map.insert(id, bind(g, &self.layout, &self.sampler, view));
    }
    pub fn ensure(&mut self, g: &Gpu, w: &World, id: u32) -> Result<(), String> {
        if id == 0 || self.map.contains_key(&id) {
            return Ok(());
        }
        let path = w.str(Str(id));
        let r = w.read_asset(path).ok_or("cannot read file".to_string()).and_then(|b| self.insert_encoded(g, id, &b));
        if r.is_err() {
            self.map.insert(id, self.white.clone());
        }
        r.map_err(|e| format!("{path}: {e}"))
    }
    pub fn insert_encoded(&mut self, g: &Gpu, id: u32, bytes: &[u8]) -> Result<(), String> {
        let mut img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        let max = g.device.limits().max_texture_dimension_2d;
        if img.width() > max || img.height() > max {
            img = img.resize(max, max, image::imageops::FilterType::Triangle);
        }
        let img = img.into_rgba8();
        let view = upload(g, img.width(), img.height(), img.into_raw());
        self.insert_view(g, id, &view);
        Ok(())
    }
}

fn bind(g: &Gpu, layout: &wgpu::BindGroupLayout, sampler: &wgpu::Sampler, view: &wgpu::TextureView) -> wgpu::BindGroup {
    g.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// Uploads sRGB pixels with a full mip chain.
fn upload(g: &Gpu, w: u32, h: u32, mut px: Vec<u8>) -> wgpu::TextureView {
    let mips = 32 - w.max(h).leading_zeros();
    let t = g.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut w, mut h) = (w, h);
    for level in 0..mips {
        g.queue.write_texture(
            wgpu::TexelCopyTextureInfo { mip_level: level, ..t.as_image_copy() },
            &px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        if level + 1 < mips {
            (px, w, h) = halve(&px, w, h);
        }
    }
    t.create_view(&Default::default())
}

/// 2x2 box filter. Squares approximate sRGB decoding, which is close enough for mips and fast.
/// Colour is weighted by alpha so transparent texels do not bleed in.
fn halve(px: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let mut c = [0u32; 3];
            let mut a = 0u32;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = (((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4) as usize;
                let pa = px[i + 3] as u32;
                a += pa;
                for k in 0..3 {
                    c[k] += px[i + k] as u32 * px[i + k] as u32 * pa;
                }
            }
            out.extend(c.map(|c| ((c / a.max(1)) as f32).sqrt().round() as u8));
            out.push((a / 4) as u8);
        }
    }
    (out, nw, nh)
}
