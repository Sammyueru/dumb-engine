use crate::*;
use ash::vk::{self, Handle};
use openxr as xr;
use std::{
    ffi::{CStr, c_void},
    time::Instant,
};
use wgpu_hal::{self as hal, api::Vulkan};

/// Lets the Steam Frame's controllers be themselves. Without it they pretend to be Touch controllers.
const FRAME_CONTROLLER: &[u8] = b"XR_VALVE_frame_controller_interaction\0";

const VIEWS: xr::ViewConfigurationType = xr::ViewConfigurationType::PRIMARY_STEREO;

/// The wgpu objects created for the headset.
pub struct XrGpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

struct Actions {
    set: xr::ActionSet,
    grip: [xr::Space; 2],
    aim: [xr::Space; 2],
    grip_action: xr::Action<xr::Posef>,
    /// Must outlive its spaces.
    _aim_action: xr::Action<xr::Posef>,
    select: xr::Action<f32>,
    grab: xr::Action<f32>,
    stick: xr::Action<xr::Vector2f>,
    stick_down: xr::Action<bool>,
    primary: xr::Action<bool>,
    secondary: xr::Action<bool>,
    haptic: xr::Action<xr::Haptic>,
    paths: [xr::Path; 2],
    /// The profile of bare hands, which some runtimes deliver as if they were controllers.
    hand_profile: Option<xr::Path>,
}

/// A running OpenXR session. Drop it before the last wgpu handle.
pub struct Xr {
    // Field order is drop order: images and spaces go before the session, the session before the instance.
    images: Vec<[wgpu::TextureView; 2]>,
    swapchain: xr::Swapchain<xr::Vulkan>,
    trackers: Option<[xr::HandTracker; 2]>,
    actions: Actions,
    stage: xr::Space,
    waiter: xr::FrameWaiter,
    stream: xr::FrameStream<xr::Vulkan>,
    session: xr::Session<xr::Vulkan>,
    instance: xr::Instance,
    blend: xr::EnvironmentBlendMode,
    /// Whether the headset can show the room behind what is drawn.
    pub can_passthrough: bool,
    running: bool,
    /// Whether this program is in front, and not a menu of the system.
    pub focused: bool,
    /// When the last frame was shown.
    last: Option<xr::Time>,
    sharpness: Sharpness,
    /// When the runtime let the current frame begin, and the seconds from then until the last one was
    /// handed to the graphics card.
    begun: Instant,
    cpu: f32,
    /// With `DUMB_XR_STATS`: frames and missed ones since the last report.
    stats: Option<(u32, u32)>,
    recommended: (u32, u32),
    /// Of the images. [`Frame::size`] is the part that is used.
    pub size: (u32, u32),
    pub format: wgpu::TextureFormat,
    pub runtime: String,
    device: wgpu::Device,
}

/// A frame between [`Xr::begin`] and [`Xr::end`].
pub struct Frame {
    time: xr::Time,
    views: Vec<xr::View>,
    visible: bool,
    image: Option<usize>,
    /// Pixels to draw, from the top left of the image.
    pub size: (u32, u32),
    /// Seconds between when the last frame and this one are shown. Steadier than any clock here, so
    /// that what moves does not shake.
    pub dt: f32,
    pub eyes: [Eye; 2],
    pub state: XrState,
}
fn pose(p: xr::Posef) -> Pose {
    let (o, t) = (p.orientation, p.position);
    // Runtimes report a zero quaternion when tracking was never valid.
    let q = Quat::from_xyzw(o.x, o.y, o.z, o.w);
    Pose { position: vec3(t.x, t.y, t.z), rotation: if q.length_squared() < 0.5 { Quat::IDENTITY } else { q.normalize() } }
}

fn located(l: &xr::SpaceLocation) -> bool {
    l.location_flags.contains(xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID)
}

#[cfg(not(target_os = "android"))]
fn platform() {}
#[cfg(target_os = "android")]
fn platform() -> xr::AndroidPlatformInfo {
    let c = ndk_context::android_context();
    // SAFETY: android-activity keeps these valid for the life of the process.
    unsafe { xr::AndroidPlatformInfo::new(c.vm(), c.context()) }
}

#[cfg(not(target_os = "linux"))]
fn load() -> Result<xr::Entry, String> {
    // SAFETY: the system's OpenXR loader follows the specification.
    unsafe { xr::Entry::load(&platform()) }.map_err(|e| format!("no OpenXR loader: {e}"))
}
/// Not every Linux has a loader in its library path. SteamOS on the Steam Frame has none, but SteamVR
/// brings its own there.
#[cfg(target_os = "linux")]
fn load() -> Result<xr::Entry, String> {
    const NAME: &str = "libopenxr_loader.so.1";
    let beside = std::env::current_exe().ok().map(|p| p.with_file_name(NAME)).filter(|p| p.exists());
    let steamvr = cfg!(target_arch = "aarch64").then(|| "/opt/steamvr/bin/linuxarm64/libopenxr_loader.so".into());
    let mut errors = vec![];
    for path in beside.into_iter().chain([NAME.into()]).chain(steamvr) {
        // SAFETY: a file with this name is an OpenXR loader, which follows the specification.
        match unsafe { xr::Entry::load_from(&path, &platform()) } {
            Ok(e) => return Ok(e),
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("no OpenXR loader: {}", errors.join("; ")))
}

impl Xr {
    /// Whether an OpenXR runtime with Vulkan support is installed. A headset may still be missing.
    pub fn available() -> bool {
        load().is_ok_and(|e| e.enumerate_extensions().is_ok_and(|x| x.khr_vulkan_enable2))
    }

    pub fn start(app: &str) -> Result<(Xr, XrGpu), String> {
        let entry = load()?;
        let have = entry.enumerate_extensions().map_err(|e| format!("no OpenXR runtime: {e}"))?;
        if !have.khr_vulkan_enable2 {
            return Err("the OpenXR runtime does not support Vulkan".into());
        }
        let mut ext = xr::ExtensionSet::default();
        ext.khr_vulkan_enable2 = true;
        ext.ext_hand_tracking = have.ext_hand_tracking;
        ext.ext_hand_interaction = have.ext_hand_interaction;
        ext.other.extend(have.other.iter().filter(|e| *e == FRAME_CONTROLLER).cloned());
        #[cfg(target_os = "android")]
        {
            ext.khr_android_create_instance = true;
        }
        let info = xr::ApplicationInfo {
            // OpenXR limits names to 127 bytes and forbids empty ones.
            application_name: if app.is_empty() || app.len() > 127 { "Dumb Engine game" } else { app },
            application_version: 1,
            engine_name: "Dumb Engine",
            engine_version: 1,
            api_version: xr::Version::new(1, 0, 0),
        };
        let s = |what: &'static str| move |e: xr::sys::Result| format!("OpenXR: {what}: {e}");
        let instance = entry.create_instance(&info, &ext, &[], &platform()).map_err(s("create instance"))?;
        let runtime = instance.properties().map(|p| format!("{} {}", p.runtime_name, p.runtime_version)).unwrap_or_default();
        let system = instance.system(xr::FormFactor::HEAD_MOUNTED_DISPLAY).map_err(s("no headset"))?;
        // The first is the one the runtime likes best, which on see-through headsets need not be opaque.
        let blends = instance.enumerate_environment_blend_modes(system, VIEWS).map_err(s("blend modes"))?;
        let opaque = blends.iter().find(|b| **b == xr::EnvironmentBlendMode::OPAQUE);
        let blend = *opaque.or(blends.first()).ok_or("no blend modes")?;
        let can_passthrough = blends.contains(&xr::EnvironmentBlendMode::ALPHA_BLEND);
        // The specification requires this call before creating a session.
        instance.graphics_requirements::<xr::Vulkan>(system).map_err(s("graphics requirements"))?;

        let (gpu, session_info) = create_gpu(&instance, system)?;
        // SAFETY: the Vulkan objects were created through this runtime and stay alive with `gpu`.
        let (session, waiter, stream) = unsafe { instance.create_session::<xr::Vulkan>(system, &session_info) }.map_err(s("create session"))?;

        // A floor-level origin when the runtime has one.
        let spaces = session.enumerate_reference_spaces().map_err(s("spaces"))?;
        let kind = if spaces.contains(&xr::ReferenceSpaceType::STAGE) { xr::ReferenceSpaceType::STAGE } else { xr::ReferenceSpaceType::LOCAL };
        let stage = session.create_reference_space(kind, xr::Posef::IDENTITY).map_err(s("reference space"))?;

        let actions = Actions::new(&instance, &session, ext.ext_hand_interaction).map_err(s("actions"))?;
        let trackers = (ext.ext_hand_tracking && instance.supports_hand_tracking(system).unwrap_or(false))
            .then(|| Some([session.create_hand_tracker(xr::Hand::LEFT).ok()?, session.create_hand_tracker(xr::Hand::RIGHT).ok()?]))
            .flatten();

        // One two-layer swapchain.
        let views = instance.enumerate_view_configuration_views(system, VIEWS).map_err(s("views"))?;
        let v = views.first().ok_or("no views")?;
        let recommended = (v.recommended_image_rect_width, v.recommended_image_rect_height);
        let largest = |r: u32, max: u32| ((r as f32 * Sharpness::MAX) as u32).min(max).max(r);
        let size = (largest(recommended.0, v.max_image_rect_width), largest(recommended.1, v.max_image_rect_height));
        let formats = session.enumerate_swapchain_formats().map_err(s("formats"))?;
        let (vk_format, format) = [
            (vk::Format::R8G8B8A8_SRGB, wgpu::TextureFormat::Rgba8UnormSrgb),
            (vk::Format::B8G8R8A8_SRGB, wgpu::TextureFormat::Bgra8UnormSrgb),
        ]
        .into_iter()
        .find(|f| formats.contains(&(f.0.as_raw() as u32)))
        .ok_or("the headset offers no 8-bit sRGB format")?;
        let swapchain = session
            .create_swapchain(&xr::SwapchainCreateInfo {
                create_flags: xr::SwapchainCreateFlags::EMPTY,
                usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT | xr::SwapchainUsageFlags::SAMPLED,
                format: vk_format.as_raw() as u32,
                sample_count: 1,
                width: size.0,
                height: size.1,
                face_count: 1,
                array_size: 2,
                mip_count: 1,
            })
            .map_err(s("create swapchain"))?;
        let images = swapchain.enumerate_images().map_err(s("swapchain images"))?;
        let images = images.into_iter().map(|i| wrap_image(&gpu.device, vk::Image::from_raw(i as _), size, format)).collect::<Result<_, _>>()?;

        let xr = Xr { images, swapchain, trackers, actions, stage, waiter, stream, session, instance, blend, can_passthrough, running: false, focused: false, last: None, sharpness: Default::default(), begun: Instant::now(), cpu: 0.0, stats: std::env::var_os("DUMB_XR_STATS").map(|_| (0, 0)), recommended, size, format, runtime, device: gpu.device.clone() };
        Ok((xr, gpu))
    }

    /// Whether this runtime reports finger joints.
    pub fn has_hand_tracking(&self) -> bool {
        self.trackers.is_some()
    }

    /// Handles session events. Call every frame.
    pub fn poll(&mut self) -> Status {
        let mut buf = xr::EventDataBuffer::new();
        loop {
            match self.instance.poll_event(&mut buf) {
                Ok(Some(xr::Event::SessionStateChanged(e))) => {
                    self.focused = e.state() == xr::SessionState::FOCUSED;
                    match e.state() {
                        xr::SessionState::READY => self.running = self.session.begin(VIEWS).is_ok(),
                        xr::SessionState::STOPPING => {
                            let _ = self.session.end();
                            self.running = false;
                        }
                        xr::SessionState::EXITING | xr::SessionState::LOSS_PENDING => return Status::Exit,
                        _ => {}
                    }
                }
                Ok(Some(xr::Event::InstanceLossPending(_))) | Err(_) => return Status::Exit,
                Ok(Some(_)) => {}
                Ok(None) => break,
            }
        }
        if self.running {
            return Status::Running;
        }
        self.last = None;
        Status::Idle
    }

    /// Asks the runtime to end the session; [`Xr::poll`] returns `Exit` once it has.
    pub fn request_exit(&self) {
        let _ = self.session.request_exit();
    }

    /// Waits for the headset's next frame and reads tracking for the time it will be shown. `gpu` is how
    /// many seconds the graphics card needed for a recent frame, if known.
    pub fn begin(&mut self, gpu: Option<f32>) -> Result<Frame, String> {
        let s = |what: &'static str| move |e: xr::sys::Result| format!("OpenXR: {what}: {e}");
        let fs = self.waiter.wait().map_err(s("wait"))?;
        self.begun = Instant::now();
        self.stream.begin().map_err(s("begin"))?;
        let time = fs.predicted_display_time;
        let period = (fs.predicted_display_period.as_nanos() as f32 * 1e-9).clamp(1e-3, 0.1);
        let dt = self.last.replace(time).map_or(period, |l| ((time.as_nanos() - l.as_nanos()) as f32 * 1e-9).clamp(0.0, 0.1));
        if fs.should_render {
            self.sharpness.step(period, dt > period * 1.5, gpu.map(|g| share(g, self.cpu, period)));
        }
        let k = self.sharpness.scale;
        let part = |r: u32, max: u32| ((r as f32 * k) as u32).next_multiple_of(8).min(max);
        let size = (part(self.recommended.0, self.size.0), part(self.recommended.1, self.size.1));
        if let Some((n, missed)) = &mut self.stats {
            *n += 1;
            *missed += (dt > period * 1.5) as u32;
            if *n as f32 * period >= 2.0 {
                let gpu = gpu.map_or("unknown".into(), |g| format!("{:.1} ms", g * 1e3));
                eprintln!("XR: {}x{} per eye, processor {:.1} ms, graphics card {gpu}, of {:.1} ms, {missed} of {n} frames late", size.0, size.1, self.cpu * 1e3, period * 1e3);
                (*n, *missed) = (0, 0);
            }
        }
        let (_, views) = self.session.locate_views(VIEWS, time, &self.stage).map_err(s("locate views"))?;
        let eye = |v: &xr::View| Eye {
            pose: pose(v.pose),
            tangents: [v.fov.angle_left, v.fov.angle_right, v.fov.angle_down, v.fov.angle_up].map(f32::tan),
        };
        let eyes = [eye(&views[0]), eye(&views[1])];
        let head = Pose { position: (eyes[0].pose.position + eyes[1].pose.position) * 0.5, rotation: eyes[0].pose.rotation };
        let state = XrState { active: true, can_passthrough: self.can_passthrough, head, hands: self.hands(time) };
        Ok(Frame { time, views, visible: fs.should_render, image: None, size, dt, eyes, state })
    }

    /// What to draw into, or nothing while the headset asks for nothing. Ask right before drawing: it may
    /// have to wait until the headset is done with an older frame.
    pub fn targets(&mut self, f: &mut Frame) -> Result<Option<[wgpu::TextureView; 2]>, String> {
        let s = |what: &'static str| move |e: xr::sys::Result| format!("OpenXR: {what}: {e}");
        if f.visible && f.image.is_none() {
            let i = self.swapchain.acquire_image().map_err(s("acquire"))?;
            self.swapchain.wait_image(xr::Duration::INFINITE).map_err(s("wait image"))?;
            f.image = Some(i as usize);
        }
        Ok(f.image.map(|i| self.images[i].clone()))
    }

    /// Submits a frame, once the graphics card is done with it. All rendering must have been submitted to
    /// the queue. With `passthrough`, the room shows wherever the picture is transparent; its colours must be
    /// multiplied by their alpha.
    pub fn end(&mut self, f: Frame, passthrough: bool) -> Result<(), String> {
        let passthrough = passthrough && self.can_passthrough;
        let blend = if passthrough { xr::EnvironmentBlendMode::ALPHA_BLEND } else { self.blend };
        let e = |e: xr::sys::Result| format!("OpenXR: end frame: {e}");
        if f.image.is_none() {
            return self.stream.end(f.time, blend, &[]).map_err(e);
        }
        // SteamVR on the Steam Frame shows an image as soon as it is released, even if it is half drawn. An
        // eye then still has an older picture in it, which looks double.
        self.cpu = self.begun.elapsed().as_secs_f32();
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("XR: wait for the graphics card: {e}"))?;
        self.swapchain.release_image().map_err(e)?;
        let rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di { width: f.size.0 as i32, height: f.size.1 as i32 },
        };
        let views: Vec<_> = f
            .views
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let sub = xr::SwapchainSubImage::new().swapchain(&self.swapchain).image_array_index(i as u32).image_rect(rect);
                xr::CompositionLayerProjectionView::new().pose(v.pose).fov(v.fov).sub_image(sub)
            })
            .collect();
        let flags = if passthrough { xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA } else { xr::CompositionLayerFlags::EMPTY };
        let layer = xr::CompositionLayerProjection::new().layer_flags(flags).space(&self.stage).views(&views);
        self.stream.end(f.time, blend, &[&layer]).map_err(e)
    }

    /// A short vibration, `strength` from 0 to 1. Hands ignore it.
    pub fn haptic(&self, hand: usize, strength: f32, seconds: f32) {
        let v = xr::HapticVibration::new()
            .amplitude(strength.clamp(0.0, 1.0))
            .frequency(xr::FREQUENCY_UNSPECIFIED)
            .duration(xr::Duration::from_nanos((seconds * 1e9) as i64));
        let _ = self.actions.haptic.apply_feedback(&self.session, self.actions.paths[hand & 1], &v);
    }

    fn hands(&self, time: xr::Time) -> [XrHandState; 2] {
        let a = &self.actions;
        // Fails harmlessly while the session is not focused; actions then read as inactive.
        let _ = self.session.sync_actions(&[xr::ActiveActionSet::new(&a.set)]);
        std::array::from_fn(|i| {
            let p = a.paths[i];
            let float = |x: &xr::Action<f32>| x.state(&self.session, p).map_or(0.0, |s| s.current_state);
            let bool = |x: &xr::Action<bool>| x.state(&self.session, p).is_ok_and(|s| s.current_state);
            let tracked = a.grip_action.is_active(&self.session, p).unwrap_or(false);
            let grip = a.grip[i].locate(&self.stage, time).ok().filter(|l| tracked && located(l));
            let bare = a.hand_profile.is_some_and(|h| self.session.current_interaction_profile(p) == Ok(h));
            let controller = grip.map(|g| {
                let aim = a.aim[i].locate(&self.stage, time).ok().filter(located).unwrap_or(g);
                let st = a.stick.state(&self.session, p).map_or(Vec2::ZERO, |s| vec2(s.current_state.x, s.current_state.y));
                XrHandState {
                    source: if bare { HandSource::Hands } else { HandSource::Controller },
                    grip: pose(g.pose),
                    aim: pose(aim.pose),
                    select: float(&a.select),
                    grab: float(&a.grab),
                    stick: st,
                    stick_down: bool(&a.stick_down),
                    primary: bool(&a.primary),
                    secondary: bool(&a.secondary),
                    joints: None,
                }
            });
            let joints = self.trackers.as_ref().and_then(|t| self.stage.locate_hand_joints(&t[i], time).ok().flatten()).and_then(|j| {
                let need = xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID;
                j.iter().all(|j| j.location_flags.contains(need)).then(|| std::array::from_fn(|k| pose(j[k].pose)))
            });
            merge(controller, joints)
        })
    }
}

impl Actions {
    fn new(i: &xr::Instance, s: &xr::Session<xr::Vulkan>, hand_interaction: bool) -> xr::Result<Self> {
        let set = i.create_action_set("game", "Game", 0)?;
        let paths = [i.string_to_path("/user/hand/left")?, i.string_to_path("/user/hand/right")?];
        let grip_action = set.create_action::<xr::Posef>("grip", "Hold", &paths)?;
        let aim = set.create_action::<xr::Posef>("aim", "Point", &paths)?;
        let select = set.create_action::<f32>("select", "Select", &paths)?;
        let grab = set.create_action::<f32>("grab", "Grab", &paths)?;
        let stick = set.create_action::<xr::Vector2f>("stick", "Move", &paths)?;
        let stick_down = set.create_action::<bool>("stick_down", "Press the stick", &paths)?;
        let primary = set.create_action::<bool>("primary", "Primary button", &paths)?;
        let secondary = set.create_action::<bool>("secondary", "Secondary button", &paths)?;
        let haptic = set.create_action::<xr::Haptic>("haptic", "Vibration", &paths)?;

        // (profile, select, grab, stick, primary, secondary); buttons may differ left/right.
        type P = (&'static str, &'static str, &'static str, &'static str, [&'static str; 2], [&'static str; 2]);
        const PROFILES: &[P] = &[
            ("khr/simple_controller", "select/click", "", "", ["menu/click"; 2], [""; 2]),
            ("oculus/touch_controller", "trigger/value", "squeeze/value", "thumbstick", ["x/click", "a/click"], ["y/click", "b/click"]),
            ("valve/frame_controller_valve", "trigger/value", "squeeze/value", "thumbstick", ["dpad_down/click", "a/click"], ["dpad_up/click", "b/click"]),
            ("valve/index_controller", "trigger/value", "squeeze/value", "thumbstick", ["a/click"; 2], ["b/click"; 2]),
            ("htc/vive_controller", "trigger/value", "squeeze/click", "trackpad", ["trackpad/click"; 2], ["menu/click"; 2]),
            ("microsoft/motion_controller", "trigger/value", "squeeze/click", "thumbstick", ["trackpad/click"; 2], ["menu/click"; 2]),
        ];
        for (profile, sel, gr, st, pri, sec) in PROFILES {
            let mut b = vec![];
            for (h, side) in ["left", "right"].iter().enumerate() {
                let p = |x: &str| i.string_to_path(&format!("/user/hand/{side}/{x}"));
                b.push(xr::Binding::new(&grip_action, p("input/grip/pose")?));
                b.push(xr::Binding::new(&aim, p("input/aim/pose")?));
                b.push(xr::Binding::new(&haptic, p("output/haptic")?));
                b.push(xr::Binding::new(&select, p(&format!("input/{sel}"))?));
                if !gr.is_empty() {
                    b.push(xr::Binding::new(&grab, p(&format!("input/{gr}"))?));
                }
                if !st.is_empty() {
                    b.push(xr::Binding::new(&stick, p(&format!("input/{st}"))?));
                }
                b.push(xr::Binding::new(&primary, p(&format!("input/{}", pri[h]))?));
                if !sec[h].is_empty() {
                    b.push(xr::Binding::new(&secondary, p(&format!("input/{}", sec[h]))?));
                }
            }
            // Runtimes reject profiles they do not know; the others still work. One unknown input is enough
            // for that, and not every runtime may know that this stick can be pressed.
            let path = i.string_to_path(&format!("/interaction_profiles/{profile}"))?;
            let plain = b.len();
            if *st == "thumbstick" {
                for side in ["left", "right"] {
                    b.push(xr::Binding::new(&stick_down, i.string_to_path(&format!("/user/hand/{side}/input/thumbstick/click"))?));
                }
            }
            if i.suggest_interaction_profile_bindings(path, &b).is_err() && b.len() > plain {
                let _ = i.suggest_interaction_profile_bindings(path, &b[..plain]);
            }
        }
        // With hand interaction on, runtimes without joints still deliver pinch and grasp.
        let mut hand_profile = None;
        if hand_interaction {
            let mut b = vec![];
            for side in ["left", "right"] {
                let p = |x: &str| i.string_to_path(&format!("/user/hand/{side}/input/{x}"));
                b.push(xr::Binding::new(&grip_action, p("grip/pose")?));
                b.push(xr::Binding::new(&aim, p("aim/pose")?));
                b.push(xr::Binding::new(&select, p("pinch_ext/value")?));
                b.push(xr::Binding::new(&grab, p("grasp_ext/value")?));
            }
            let path = i.string_to_path("/interaction_profiles/ext/hand_interaction_ext")?;
            let _ = i.suggest_interaction_profile_bindings(path, &b);
            hand_profile = Some(path);
        }
        s.attach_action_sets(&[&set])?;
        let space = |a: &xr::Action<xr::Posef>, h: usize| a.create_space(s, paths[h], xr::Posef::IDENTITY);
        Ok(Actions {
            grip: [space(&grip_action, 0)?, space(&grip_action, 1)?],
            aim: [space(&aim, 0)?, space(&aim, 1)?],
            set,
            grip_action,
            _aim_action: aim,
            select,
            grab,
            stick,
            stick_down,
            primary,
            secondary,
            haptic,
            paths,
            hand_profile,
        })
    }
}

/// Creates instance and device through the runtime and wraps them for wgpu.
fn create_gpu(instance: &xr::Instance, system: xr::SystemId) -> Result<(XrGpu, xr::vulkan::SessionCreateInfo), String> {
    let err = |what: &str, e: &dyn std::fmt::Display| format!("XR Vulkan setup: {what}: {e}");
    let vkerr = |r: Result<Result<*const c_void, i32>, xr::sys::Result>, what: &str| match r {
        Ok(Ok(h)) => Ok(h as u64),
        Ok(Err(v)) => Err(err(what, &vk::Result::from_raw(v))),
        Err(e) => Err(err(what, &e)),
    };
    // The runtime may still use these after wgpu is done, so wgpu never destroys them (see the no-op
    // drop callbacks). They live until the process exits, as does the session in practice.
    let keep = || Some(Box::new(|| {}) as hal::DropCallback);
    // SAFETY: handles are created from the matching loader and parents, with the extensions and
    // features wgpu-hal asked for, exactly as from_raw and device_from_raw demand.
    unsafe {
        let entry = ash::Entry::load().map_err(|e| err("no Vulkan loader", &e))?;
        // The newest version up to 1.3. wgpu picks core or extension entry points by the GPU's version, and
        // drivers hide core functions newer than what the instance asked for.
        let loader = entry.try_enumerate_instance_version().ok().flatten().unwrap_or(vk::API_VERSION_1_1);
        let version = loader.clamp(vk::API_VERSION_1_1, vk::API_VERSION_1_3);
        let gipa: xr::sys::platform::VkGetInstanceProcAddr = std::mem::transmute(entry.static_fn().get_instance_proc_addr);
        let flags = wgpu::InstanceFlags::empty();
        let exts = hal::vulkan::Instance::desired_extensions(&entry, version, flags).map_err(|e| err("extensions", &e))?;
        let ext_ptrs: Vec<_> = exts.iter().map(|e| e.as_ptr()).collect();
        let app = vk::ApplicationInfo::default().api_version(version);
        let ci = vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&ext_ptrs);
        let raw = vkerr(instance.create_vulkan_instance(system, gipa, &ci as *const _ as _), "create instance")?;
        let vk_instance = ash::Instance::load(entry.static_fn(), vk::Instance::from_raw(raw));
        let physical = instance.vulkan_graphics_device(system, raw as _).map_err(|e| err("find GPU", &e))?;
        let vk_physical = vk::PhysicalDevice::from_raw(physical as u64);

        let hal_instance = hal::vulkan::Instance::from_raw(
            entry, vk_instance.clone(), version, 0, None, exts, flags, Default::default(), false, keep(),
        )
        .map_err(|e| err("wrap instance", &e))?;
        let exposed = hal_instance.expose_adapter(vk_physical).ok_or("XR Vulkan setup: wgpu cannot use this GPU")?;

        let family = vk_instance
            .get_physical_device_queue_family_properties(vk_physical)
            .iter()
            .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            .ok_or("no graphics queue")? as u32;
        // To measure how long drawing takes; see `Sharpness`.
        let features = exposed.features & wgpu::Features::TIMESTAMP_QUERY;
        let limits = wgpu::Limits::downlevel_defaults().using_resolution(exposed.capabilities.limits.clone());
        let dev_exts: Vec<&'static CStr> = exposed.adapter.required_device_extensions(features);
        let dev_ptrs: Vec<_> = dev_exts.iter().map(|e| e.as_ptr()).collect();
        let mut enabled = exposed.adapter.physical_device_features(&dev_exts, features);
        let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
        let ci = enabled.add_to_device_create(vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_extension_names(&dev_ptrs));
        let raw_dev = vkerr(instance.create_vulkan_device(system, gipa, physical, &ci as *const _ as _), "create device")?;
        let vk_device = ash::Device::load(vk_instance.fp_v1_0(), vk::Device::from_raw(raw_dev));
        let hints = wgpu::MemoryHints::MemoryUsage;
        let open = exposed
            .adapter
            .device_from_raw(vk_device, keep(), &dev_exts, features, &limits, &hints, family, 0)
            .map_err(|e| err("wrap device", &e))?;

        let winstance = wgpu::Instance::from_hal::<Vulkan>(hal_instance);
        let adapter = winstance.create_adapter_from_hal(exposed);
        let desc = wgpu::DeviceDescriptor { required_features: features, required_limits: limits, memory_hints: hints, ..Default::default() };
        let (device, queue) = adapter.create_device_from_hal(open, &desc).map_err(|e| err("open device", &e))?;
        let info = xr::vulkan::SessionCreateInfo {
            instance: raw as _,
            physical_device: physical,
            device: raw_dev as _,
            queue_family_index: family,
            queue_index: 0,
        };
        Ok((XrGpu { instance: winstance, adapter, device, queue }, info))
    }
}

fn wrap_image(d: &wgpu::Device, image: vk::Image, (width, height): (u32, u32), format: wgpu::TextureFormat) -> Result<[wgpu::TextureView; 2], String> {
    let size = wgpu::Extent3d { width, height, depth_or_array_layers: 2 };
    let desc = hal::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUses::COLOR_TARGET,
        memory_flags: hal::MemoryFlags::empty(),
        view_formats: vec![],
    };
    // SAFETY: the image belongs to the swapchain, which outlives these views; the runtime hands images
    // over, and expects them back, in the color attachment layout.
    let t = unsafe {
        let dev = d.as_hal::<Vulkan>().ok_or("not a Vulkan device")?;
        let t = dev.texture_from_raw(image, &desc, Some(Box::new(|| {})), hal::vulkan::TextureMemory::External);
        drop(dev);
        d.create_texture_from_hal::<Vulkan>(
            t,
            &wgpu::TextureDescriptor {
                label: Some("headset image"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            },
            wgpu::TextureUses::COLOR_TARGET,
        )
    };
    Ok([0, 1].map(|l| {
        t.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: l,
            array_layer_count: Some(1),
            ..Default::default()
        })
    }))
}
