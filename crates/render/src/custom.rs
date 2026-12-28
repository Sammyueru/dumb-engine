//! Pipelines for shader circuits.

use crate::*;

pub struct Custom {
    pub mesh: wgpu::RenderPipeline,
    pub blend: wgpu::RenderPipeline,
    /// Only for those that move the mesh; for others the usual one will do.
    pub shadow: Option<wgpu::RenderPipeline>,
    pub transparent: bool,
}

pub struct Shaders {
    main: wgpu::PipelineLayout,
    shadow: wgpu::PipelineLayout,
    /// By the asset's string id. `None` for broken ones, which look as if there was no shader.
    pub map: HashMap<u32, Option<Custom>>,
}

impl Shaders {
    pub fn new(main: wgpu::PipelineLayout, shadow: wgpu::PipelineLayout) -> Self {
        Shaders { main, shadow, map: HashMap::new() }
    }

    pub fn get(&self, id: u32) -> Option<&Custom> {
        if id == 0 { None } else { self.map.get(&id)?.as_ref() }
    }

    pub fn ensure(&mut self, g: &Gpu, opts: &RenderOptions, w: &mut World, id: u32, failed: &mut Vec<String>) {
        if self.map.contains_key(&id) {
            return;
        }
        let path = w.str(Str(id)).to_string();
        let r = load(w, &path).and_then(|code| self.build(g, opts, &path, &code));
        self.map.insert(id, r.map_err(|e| failed.push(format!("{path}: {e}"))).ok());
    }

    fn build(&self, g: &Gpu, opts: &RenderOptions, path: &str, code: &str) -> Result<Custom, String> {
        let d = &g.device;
        // Otherwise a mistake in the shader would end the program.
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let source = include_str!("shader.wgsl").replace("//+ ", "") + code;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(path), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let buffers = [Some(VERTICES), Some(INSTANCES)];
        let pipe = |layout, vs, fs, blend, compare| {
            pipeline(d, opts, &module, path, layout, vs, fs, &buffers, wgpu::PrimitiveTopology::TriangleList, blend, !blend, compare)
        };
        use wgpu::CompareFunction::{GreaterEqual, LessEqual};
        let custom = Custom {
            mesh: pipe(&self.main, "mesh_vs", Some("mesh_opaque_fs"), false, GreaterEqual),
            blend: pipe(&self.main, "mesh_vs", Some("mesh_fs"), true, GreaterEqual),
            shadow: code.contains("const DISPLACES = true;").then(|| pipe(&self.shadow, "shadow_offset_vs", None, false, LessEqual)),
            transparent: code.contains("const TRANSPARENT = true;"),
        };
        match block_on(scope.pop()) {
            Some(e) => Err(e.to_string()),
            None => Ok(custom),
        }
    }
}

/// The WGSL of a shader file, which exported games have in it already.
fn load(w: &mut World, path: &str) -> Result<String, String> {
    let text = w.read_asset(path).and_then(|b| String::from_utf8(b).ok()).ok_or("cannot read file")?;
    if !text.starts_with("dumbcircuit") {
        return Ok(text);
    }
    let compile = w.resource::<ShaderCompiler>().ok_or("this program cannot compile shader circuits")?.0;
    compile(w, &text)
}
