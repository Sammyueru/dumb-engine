//! Handles for moving, turning and scaling the selection in the headset, along one axis at a time.
//! They keep the same apparent size, so that they are as easy to hit far away as nearby.

use crate::{
    core::*,
    tr::*,
    viewport::{AXES, Tool, closest_on_line, round_to},
};
use dumb_engine::*;
use dumb_render::Overlay;

/// What points: the beam of a hand, or the hand itself when it is at the handle.
#[derive(Clone, Copy)]
pub enum By {
    Beam(Vec3, Vec3),
    Hand(Vec3),
}
impl By {
    /// How far along a line this is. `None` where a small movement of the hand would be a large one there.
    fn along(self, o: Vec3, d: Vec3) -> Option<f32> {
        match self {
            By::Beam(_, r) if r.dot(d).abs() > 0.985 => None,
            By::Beam(p, r) => Some(closest_on_line(o, d, (p, r))),
            By::Hand(p) => Some((p - o).dot(d)),
        }
    }
    /// Distance to a segment, and the point on it that is closest.
    fn distance(self, a: Vec3, b: Vec3) -> (f32, Vec3) {
        let (d, len) = ((b - a).normalize_or(Vec3::X), a.distance(b));
        let p = a + d * self.along(a, d).unwrap_or(0.0).clamp(0.0, len);
        match self {
            By::Beam(o, r) => (p.distance(o + r * (p - o).dot(r).max(0.0)), p),
            By::Hand(o) => (p.distance(o), p),
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    at: Vec3,
    axes: [Vec3; 3],
    len: f32,
    /// From the viewer.
    look: Vec3,
}

struct Drag {
    axis: usize,
    frame: Frame,
    /// What the pointer slides along: the axis, or for turning the tangent of the ring.
    line: (Vec3, Vec3),
    along: f32,
    amount: f32,
    start: Vec<(Entity, Affine3A, Transform)>,
}

pub struct Gizmo {
    pub tool: Tool,
    /// Follows the object's own axes.
    pub local: bool,
    drag: Option<Drag>,
}
impl Default for Gizmo {
    fn default() -> Self {
        Gizmo { tool: Tool::Move, local: false, drag: None }
    }
}

/// Radius of the rings, as a part of the gizmo's size.
const RING: f32 = 0.9;

impl Gizmo {
    /// `head` is in world space and `scale` is how large the viewer is.
    fn frame(&self, ed: &Editor, head: Vec3, scale: f32) -> Option<Frame> {
        if let Some(d) = self.drag.as_ref().filter(|_| self.tool != Tool::Move) {
            return Some(d.frame);
        }
        let (_, rot, at) = world_affine(&ed.app.world, *ed.top_selection().first()?).to_scale_rotation_translation();
        let rot = if self.local || self.tool == Tool::Scale { rot } else { Quat::IDENTITY };
        let len = (at.distance(head) * 0.2).max(0.12 * scale);
        let f = Frame { at, axes: AXES.map(|a| rot * a), len, look: (at - head).normalize_or(Vec3::NEG_Z) };
        (at.is_finite() && rot.is_finite()).then_some(f)
    }

    fn segments(&self, f: &Frame) -> Vec<(usize, Vec3, Vec3)> {
        let mut out = vec![];
        for (i, a) in f.axes.into_iter().enumerate() {
            if self.tool == Tool::Rotate {
                let (u, v) = (f.axes[(i + 1) % 3], f.axes[(i + 2) % 3]);
                let p = |k: u32| {
                    let (s, c) = (k as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
                    f.at + (u * c + v * s) * f.len * RING
                };
                // Only the half in front, so that rings do not hide each other.
                let front = |q: Vec3| (q - f.at).dot(f.look) < 0.12 * f.len;
                out.extend((0..48).map(|k| (i, p(k), p(k + 1))).filter(|s| front(s.1) && front(s.2)));
            } else if a.dot(f.look).abs() < 0.97 {
                out.push((i, f.at + a * f.len * 0.15, f.at + a * f.len));
            }
        }
        out
    }

    /// The handle that is pointed at, and where.
    pub fn hit(&self, ed: &Editor, head: Vec3, scale: f32, by: By) -> Option<(usize, Vec3)> {
        let f = self.frame(ed, head, scale)?;
        let near = match by {
            By::Beam(..) => f.len * 0.11,
            By::Hand(_) => 0.03 * scale,
        };
        let all = self.segments(&f).into_iter().map(|(i, a, b)| (i, by.distance(a, b)));
        all.filter(|(_, d)| d.0 < near).min_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|(i, d)| (i, d.1))
    }

    /// Takes hold of what [`Gizmo::hit`] found. Only one hand can.
    pub fn begin(&mut self, ed: &Editor, head: Vec3, scale: f32, by: By, (axis, point): (usize, Vec3)) -> bool {
        let Some(frame) = self.frame(ed, head, scale).filter(|_| self.drag.is_none()) else { return false };
        let a = frame.axes[axis];
        let line = if self.tool == Tool::Rotate { (point, a.cross(point - frame.at).normalize_or(a)) } else { (frame.at, a) };
        let Some(along) = by.along(line.0, line.1) else { return false };
        let w = &ed.app.world;
        let start = ed.top_selection().iter().map(|e| (*e, world_affine(w, *e), w.get::<Transform>(*e).copied().unwrap_or_default())).collect();
        self.drag = Some(Drag { axis, frame, line, along, amount: 0.0, start });
        true
    }

    pub fn end(&mut self) {
        self.drag = None;
    }

    /// Moves what is held along with the pointer.
    pub fn pull(&mut self, ed: &mut Editor, by: By, snap: bool) {
        let Some(d) = &mut self.drag else { return };
        let Some(v) = by.along(d.line.0, d.line.1).filter(|v| v.is_finite()) else { return };
        let step = |v: f32, s: f32| if snap { round_to(v, s) } else { v };
        let by = (v - d.along).clamp(-50.0 * d.frame.len, 50.0 * d.frame.len);
        let amount = match self.tool {
            Tool::Move => step(by, 0.25),
            Tool::Rotate => step(by / (d.frame.len * RING), 15f32.to_radians()),
            Tool::Scale => step(by / d.along.max(d.frame.len * 0.15), 0.1).max(-0.95),
        };
        // Just touching a handle is not a change.
        if amount == d.amount {
            return;
        }
        d.amount = amount;
        let (at, axis) = (d.frame.at, d.frame.axes[d.axis]);
        let label = t([k("Move"), k("Rotate"), k("Scale")][self.tool as usize]);
        let tool = self.tool;
        ed.change(label, Some(0x7873), |ed| {
            let w = &mut ed.app.world;
            for (e, a, old) in &d.start {
                if !w.contains(*e) {
                    continue;
                }
                match tool {
                    Tool::Move => set_world_affine(w, *e, Affine3A::from_translation(axis * amount) * *a),
                    Tool::Rotate => {
                        let turn = Affine3A::from_quat(Quat::from_axis_angle(axis, amount));
                        set_world_affine(w, *e, Affine3A::from_translation(at) * turn * Affine3A::from_translation(-at) * *a)
                    }
                    Tool::Scale => {
                        if let Some(out) = w.get_mut::<Transform>(*e) {
                            out.scale = old.scale + AXES[d.axis] * old.scale * amount;
                        }
                    }
                }
            }
        });
    }

    pub fn draw(&self, o: &mut Overlay, ed: &Editor, head: Vec3, scale: f32, hover: [Option<usize>; 2]) {
        let Some(f) = self.frame(ed, head, scale) else { return };
        for (i, a, b) in self.segments(&f) {
            let on = self.drag.as_ref().map_or(hover.contains(&Some(i)), |d| d.axis == i);
            let color = if on { Color::rgb(1.0, 0.6, 0.05) } else { [Color::rgb(1.0, 0.11, 0.11), Color::rgb(0.15, 0.68, 0.12), Color::rgb(0.08, 0.3, 1.0)][i] };
            let width = f.len * if on { 0.045 } else { 0.028 };
            o.bar(a, b, [width; 2], color, false);
            let d = f.axes[i] * f.len;
            match self.tool {
                Tool::Move => o.bar(b, b + d * 0.18, [f.len * 0.12, 0.0], color, false),
                Tool::Scale => o.bar(b, b + d * 0.1, [f.len * 0.1; 2], color, false),
                Tool::Rotate => {}
            }
        }
    }
}
