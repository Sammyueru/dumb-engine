//! WebXR. The page does the parts that are JavaScript anyway: it asks for the session when the player
//! presses its button, makes the layer, and asks for frames. For each frame it calls [`dumb_xr_frame`] with
//! the poses and what to draw into, and that calls back into the game through [`on_frame`], which uses the
//! same [`Xr`] methods as with OpenXR.
//!
//! With WebGPU, the layer comes from `XRGPUBinding`, and the renderer draws straight into its textures.
//! Browsers without that binding use a build with WebGL 2 (feature `gles`): each eye is drawn into a
//! texture, and then copied into the `XRWebGLLayer`'s framebuffer, where both eyes are side by side.

use super::*;
use std::cell::RefCell;
use wasm_bindgen::{JsCast, prelude::*};

/// Floats per eye in a frame: position 3, rotation 4, projection 16, viewport 4, layer 1, texture size 2.
const VIEW: usize = 30;
/// Floats per hand: source, grip 7, aim 7, select, grab, stick 2, stick down, primary, secondary, joints 1
/// and 25 matrices of 16.
const HAND: usize = 23 + 25 * 16;
/// Time, focus, two views, two hands.
const FRAME: usize = 2 + 2 * VIEW + 2 * HAND;

#[wasm_bindgen]
extern "C" {
    /// Defined by the page.
    #[wasm_bindgen(js_namespace = dumbXr, js_name = end)]
    fn page_end();
    #[wasm_bindgen(js_namespace = dumbXr, js_name = haptic)]
    fn page_haptic(hand: usize, strength: f32, seconds: f32);
}

struct Incoming {
    data: Vec<f32>,
    textures: js_sys::Array,
    #[cfg_attr(not(feature = "gles"), allow(dead_code))]
    framebuffer: JsValue,
}

#[derive(Default)]
struct State {
    /// The renderer's device on WebGPU, and the format it draws in.
    device: Option<(JsValue, wgpu::TextureFormat)>,
    /// A session the page started: whether the room shows through, and whether hands are tracked.
    started: Option<(bool, bool)>,
    frame: Option<Incoming>,
    ended: bool,
    hook: Option<Box<dyn FnMut()>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Called by the runtime when it has a device, so that the page can make a layer for it.
pub fn offer(device: &wgpu::Device, format: wgpu::TextureFormat) {
    let d = device.as_webgpu().map_or(JsValue::NULL, |d| d.clone().into());
    STATE.with_borrow_mut(|s| s.device = Some((d, format)));
}

/// What draws a frame in the headset. It is called by the page, outside of the window's events.
pub fn on_frame(f: impl FnMut() + 'static) {
    STATE.with_borrow_mut(|s| s.hook = Some(Box::new(f)));
}

fn call_hook() {
    // Taken out while it runs, since it comes back here through the methods of Xr.
    let Some(mut hook) = STATE.with_borrow_mut(|s| s.hook.take()) else { return };
    hook();
    STATE.with_borrow_mut(|s| {
        let _ = s.hook.get_or_insert(hook);
    });
}

/// For the page: the renderer's `GPUDevice` and the name of its format, or a device of `null` when this
/// build draws with WebGL.
#[wasm_bindgen]
pub fn dumb_xr_device() -> js_sys::Array {
    STATE.with_borrow(|s| {
        let (d, f) = s.device.clone().unwrap_or((JsValue::NULL, wgpu::TextureFormat::Rgba8UnormSrgb));
        let name = match f {
            wgpu::TextureFormat::Bgra8UnormSrgb => "bgra8unorm-srgb",
            wgpu::TextureFormat::Bgra8Unorm => "bgra8unorm",
            wgpu::TextureFormat::Rgba8Unorm => "rgba8unorm",
            _ => "rgba8unorm-srgb",
        };
        js_sys::Array::of2(&d, &name.into())
    })
}

/// For the page: a session began.
#[wasm_bindgen]
pub fn dumb_xr_started(passthrough: bool, hands: bool) {
    STATE.with_borrow_mut(|s| (s.started, s.ended, s.frame) = (Some((passthrough, hands)), false, None));
}

/// For the page: the session is over. The game goes on in the window.
#[wasm_bindgen]
pub fn dumb_xr_ended() {
    STATE.with_borrow_mut(|s| (s.ended, s.frame, s.started) = (true, None, None));
    call_hook();
}

/// For the page, once per frame of the session. `textures` has the `GPUTexture` of each eye with WebGPU;
/// `framebuffer` is the layer's with WebGL.
#[wasm_bindgen]
pub fn dumb_xr_frame(data: Vec<f32>, textures: js_sys::Array, framebuffer: JsValue) {
    if data.len() != FRAME || data.iter().any(|v| !v.is_finite()) {
        return;
    }
    STATE.with_borrow_mut(|s| s.frame = Some(Incoming { data, textures, framebuffer }));
    call_hook();
    STATE.with_borrow_mut(|s| s.frame = None);
}

/// OpenXR has this too, for the same code in the runtime. WebXR needs the page's button instead.
pub struct XrGpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    _never: std::convert::Infallible,
}

pub struct Xr {
    pub can_passthrough: bool,
    /// False while the browser shows something over the game.
    pub focused: bool,
    /// Of the image drawn into this frame.
    pub size: (u32, u32),
    pub format: wgpu::TextureFormat,
    pub runtime: String,
    device: wgpu::Device,
    hands: bool,
    last: Option<f32>,
    /// With WebGL: an image for each eye, and what copies them into the layer.
    #[cfg(feature = "gles")]
    gl: Option<gl::Copy>,
}

pub struct Frame {
    /// Pixels to draw, from the top left of the image.
    pub size: (u32, u32),
    pub dt: f32,
    pub eyes: [Eye; 2],
    pub state: XrState,
    incoming: Incoming,
    #[cfg_attr(not(feature = "gles"), allow(dead_code))]
    viewports: [[f32; 4]; 2],
}

fn pose(v: &[f32]) -> Pose {
    let rotation = Quat::from_xyzw(v[3], v[4], v[5], v[6]);
    Pose { position: vec3(v[0], v[1], v[2]), rotation: if rotation.length_squared() > 0.5 { rotation.normalize() } else { Quat::IDENTITY } }
}

fn matrix_pose(m: &[f32]) -> Pose {
    let (_, rotation, position) = Mat4::from_cols_slice(m).to_scale_rotation_translation();
    Pose { position, rotation: rotation.normalize() }
}

/// WebXR's 25 joints, without a palm, in OpenXR's order of 26.
fn joints(m: &[f32]) -> [Pose; joint::COUNT] {
    let mut j = [Pose::default(); joint::COUNT];
    for (i, m) in m.chunks_exact(16).enumerate() {
        j[i + 1] = matrix_pose(m);
    }
    // Between the middle finger's metacarpal and its first bone.
    let (meta, prox) = (j[joint::MIDDLE_PROXIMAL - 1], j[joint::MIDDLE_PROXIMAL]);
    j[joint::PALM] = Pose { position: (meta.position + prox.position) * 0.5, rotation: meta.rotation };
    j
}

fn hand(h: &[f32]) -> XrHandState {
    let joints = (h[22] != 0.0).then(|| joints(&h[23..]));
    let c = match h[0] as u32 {
        1 => Some(XrHandState {
            source: HandSource::Controller,
            grip: pose(&h[1..8]),
            aim: pose(&h[8..15]),
            select: h[15].clamp(0.0, 1.0),
            grab: h[16].clamp(0.0, 1.0),
            stick: vec2(h[17], h[18]).clamp(Vec2::splat(-1.0), Vec2::ONE),
            stick_down: h[19] != 0.0,
            primary: h[20] != 0.0,
            secondary: h[21] != 0.0,
            joints: None,
        }),
        _ => None,
    };
    merge(c, joints)
}

impl Xr {
    pub fn available() -> bool {
        true
    }

    pub fn start(_app: &str) -> Result<(Xr, XrGpu), String> {
        Err("on the web, XR starts with the page's button".into())
    }

    /// A session that the page started, drawn with the window's device.
    pub fn take_session(device: &wgpu::Device, format: wgpu::TextureFormat) -> Option<Xr> {
        let (passthrough, hands) = STATE.with_borrow_mut(|s| s.started.take())?;
        Some(Xr {
            can_passthrough: passthrough,
            focused: true,
            size: (1, 1),
            format,
            runtime: "WebXR".into(),
            device: device.clone(),
            hands,
            last: None,
            #[cfg(feature = "gles")]
            gl: None,
        })
    }

    pub fn has_hand_tracking(&self) -> bool {
        self.hands
    }

    pub fn poll(&mut self) -> Status {
        STATE.with_borrow_mut(|s| match (std::mem::take(&mut s.ended), &s.frame) {
            (true, _) => Status::Exit,
            (false, Some(_)) => Status::Running,
            (false, None) => Status::Idle,
        })
    }

    pub fn request_exit(&self) {
        page_end();
    }

    pub fn begin(&mut self, _gpu: Option<f32>) -> Result<Frame, String> {
        let incoming = STATE.with_borrow_mut(|s| s.frame.take()).ok_or("no WebXR frame")?;
        let d = &incoming.data;
        let time = d[0] * 1e-3;
        let dt = self.last.replace(time).map_or(1.0 / 72.0, |l| (time - l).clamp(0.0, 0.1));
        self.focused = d[1] != 0.0;
        let view = |i: usize| &d[2 + i * VIEW..2 + (i + 1) * VIEW];
        let eye = |v: &[f32]| {
            // Tangents of the view angles, from the projection matrix (column-major).
            let p = &v[7..23];
            Eye { pose: pose(v), tangents: [(p[8] - 1.0) / p[0], (p[8] + 1.0) / p[0], (p[9] - 1.0) / p[5], (p[9] + 1.0) / p[5]] }
        };
        let eyes = [eye(view(0)), eye(view(1))];
        let viewports = [0, 1].map(|i| [23, 24, 25, 26].map(|k| view(i)[k]));
        let [_, _, w, h] = viewports[0];
        let size = ((w as u32).clamp(1, 8192), (h as u32).clamp(1, 8192));
        let head = Pose { position: (eyes[0].pose.position + eyes[1].pose.position) * 0.5, rotation: eyes[0].pose.rotation };
        let hands = [0, 1].map(|i| hand(&d[2 + 2 * VIEW + i * HAND..2 + 2 * VIEW + (i + 1) * HAND]));
        let state = XrState { active: true, can_passthrough: self.can_passthrough, head, hands };
        Ok(Frame { size, dt, eyes, state, incoming, viewports })
    }

    pub fn targets(&mut self, f: &mut Frame) -> Result<Option<[wgpu::TextureView; 2]>, String> {
        #[cfg(feature = "gles")]
        if f.incoming.framebuffer.is_truthy() {
            let gl = self.gl.get_or_insert_with(|| gl::Copy::new(&self.device));
            self.size = gl.fit(&self.device, self.format, f.size);
            return Ok(Some(gl.views()));
        }
        if f.incoming.textures.length() < 2 {
            return Ok(None);
        }
        let d = &f.incoming.data;
        let view = |i: usize| {
            let v = &d[2 + i * VIEW..2 + (i + 1) * VIEW];
            let t: wgpu::webgpu::GpuTexture = f.incoming.textures.get(i as u32).unchecked_into();
            let (layer, w, h) = (v[27] as u32, (v[28] as u32).max(1), (v[29] as u32).max(1));
            let desc = wgpu::TextureDescriptor {
                label: Some("xr"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: layer + 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            };
            let t = self.device.create_texture_from_webgpu_handle(t, &desc, None);
            let v = t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            (v, (w, h))
        };
        let ((a, size), (b, _)) = (view(0), view(1));
        self.size = size;
        Ok(Some([a, b]))
    }

    /// With WebGPU, the browser shows what was drawn when the page's frame ends. With WebGL, the eyes are
    /// copied into the layer first.
    pub fn end(&mut self, f: Frame, _passthrough: bool) -> Result<(), String> {
        #[cfg(feature = "gles")]
        if let (Some(gl), Ok(fb)) = (&self.gl, f.incoming.framebuffer.dyn_into::<web_sys::WebGlFramebuffer>()) {
            gl.copy(&self.device, &fb, f.viewports, f.size);
        }
        let _ = f;
        Ok(())
    }

    pub fn haptic(&self, hand: usize, strength: f32, seconds: f32) {
        page_haptic(hand & 1, strength.clamp(0.0, 1.0), seconds.clamp(0.0, 5.0));
    }
}

#[cfg(feature = "gles")]
mod gl {
    //! Copies the eyes into the layer of an `XRWebGLLayer`, with wgpu's own GL context.
    use glow::HasContext;
    use wgpu_hal::gles;

    const VERTEX: &str = "#version 300 es
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";
    // The eye is sRGB, so reading gives linear colours, and the layer has no encoding of its own. wgpu keeps
    // images top row first, and GL counts from the bottom.
    const FRAGMENT: &str = "#version 300 es
precision highp float;
uniform sampler2D eye;
uniform vec3 place;
out vec4 color;
void main() {
    vec2 p = gl_FragCoord.xy - place.xy;
    vec4 c = texelFetch(eye, ivec2(int(p.x), int(place.z - 1.0 - p.y)), 0);
    vec3 s = mix(c.rgb * 12.92, 1.055 * pow(c.rgb, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c.rgb));
    color = vec4(s, c.a);
}";

    pub struct Copy {
        eyes: Vec<wgpu::Texture>,
        program: Option<(glow::Program, glow::VertexArray, Option<glow::UniformLocation>)>,
    }

    /// wgpu's context. SAFETY for the callers: it is only used between wgpu's submissions, on the page's one
    /// thread, and every binding changed here is set again by wgpu before it draws (see `reset_state` in
    /// wgpu-hal), apart from the vertex array, which is put back.
    fn context<R>(d: &wgpu::Device, f: impl FnOnce(&glow::Context) -> R) -> Option<R> {
        // SAFETY: see above; the guard is dropped before wgpu is used again.
        let hal = unsafe { d.as_hal::<gles::Api>() }?;
        Some(f(hal.context().lock()))
    }

    impl Copy {
        pub fn new(d: &wgpu::Device) -> Copy {
            // SAFETY: see `context`. The shaders are fixed and small; a failure leaves the layer empty.
            let program = context(d, |gl| unsafe {
                let p = gl.create_program().ok()?;
                for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                    let s = gl.create_shader(kind).ok()?;
                    gl.shader_source(s, src);
                    gl.compile_shader(s);
                    gl.attach_shader(p, s);
                    gl.delete_shader(s);
                }
                gl.link_program(p);
                if !gl.get_program_link_status(p) {
                    return None;
                }
                let place = gl.get_uniform_location(p, "place");
                Some((p, gl.create_vertex_array().ok()?, place))
            })
            .flatten();
            Copy { eyes: vec![], program }
        }

        /// Makes the images large enough, and returns their size.
        pub fn fit(&mut self, d: &wgpu::Device, format: wgpu::TextureFormat, size: (u32, u32)) -> (u32, u32) {
            let have = self.eyes.first().map_or((0, 0), |t| (t.width(), t.height()));
            if have.0 < size.0 || have.1 < size.1 {
                let size = wgpu::Extent3d { width: size.0.max(have.0), height: size.1.max(have.1), depth_or_array_layers: 1 };
                let desc = wgpu::TextureDescriptor {
                    label: Some("xr eye"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                };
                self.eyes = (0..2).map(|_| d.create_texture(&desc)).collect();
            }
            self.eyes.first().map_or(size, |t| (t.width(), t.height()))
        }

        pub fn views(&self) -> [wgpu::TextureView; 2] {
            [0, 1].map(|i| self.eyes[i].create_view(&Default::default()))
        }

        /// Both eyes into their viewports of the layer. Everything drawn must have been submitted.
        pub fn copy(&self, d: &wgpu::Device, fb: &web_sys::WebGlFramebuffer, viewports: [[f32; 4]; 2], size: (u32, u32)) {
            let Some((program, vao, place)) = &self.program else { return };
            let raw: Vec<_> = self
                .eyes
                .iter()
                // SAFETY: the textures live in self, and are not in use by wgpu here.
                .filter_map(|t| unsafe { t.as_hal::<gles::Api>() }.and_then(|t| if let gles::TextureInner::Texture { raw, .. } = t.inner { Some(raw) } else { None }))
                .collect();
            if raw.len() != 2 {
                return;
            }
            // SAFETY: see `context`.
            context(d, |gl| unsafe {
                let before = gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING);
                gl.bind_external_framebuffer(glow::FRAMEBUFFER, fb);
                gl.use_program(Some(*program));
                gl.bind_vertex_array(Some(*vao));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_sampler(0, None);
                for (t, [x, y, w, h]) in raw.iter().zip(viewports) {
                    gl.bind_texture(glow::TEXTURE_2D, Some(*t));
                    for p in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, p, glow::NEAREST as i32);
                    }
                    let (w, h) = (w.min(size.0 as f32), h.min(size.1 as f32));
                    gl.viewport(x as i32, y as i32, w as i32, h as i32);
                    gl.uniform_3_f32(place.as_ref(), x, y, h);
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_vertex_array(before);
                gl.use_program(None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            });
        }
    }
}
