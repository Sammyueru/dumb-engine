use crate::*;

impl GlobalTransform {
    pub fn affine(&self) -> Affine3A {
        Affine3A::from_cols(self.x.into(), self.y.into(), self.z.into(), self.t.into())
    }
    pub fn from_affine(a: Affine3A) -> Self {
        GlobalTransform { x: a.x_axis.into(), y: a.y_axis.into(), z: a.z_axis.into(), t: a.translation.into() }
    }
    pub fn forward(&self) -> Vec3 {
        -self.z.normalize_or_zero()
    }
}

/// Longest parent chain followed; guards against cycles.
const MAX_DEPTH: usize = 64;

/// The world transform of `e`, computed from the hierarchy right now.
pub fn world_affine(w: &World, e: Entity) -> Affine3A {
    let mut a = Affine3A::IDENTITY;
    let mut cur = e;
    for _ in 0..=MAX_DEPTH {
        // Boxes of a user interface are where the layout puts them on their canvas.
        if let Some(p) = w.get::<UiPlace>(cur).filter(|p| p.canvas != cur) {
            a = p.local(w) * a;
            cur = p.canvas;
        }
        if let Some(t) = w.get::<Transform>(cur) {
            a = t.affine() * a;
        }
        let Some(p) = w.get::<Parent>(cur).filter(|p| w.contains(p.entity)) else { break };
        cur = p.entity;
    }
    a
}

/// Sets the local transform so that the entity ends up at `a` in world space.
pub fn set_world_affine(w: &mut World, e: Entity, a: Affine3A) {
    if let Some(p) = w.get::<UiPlace>(e).copied().filter(|p| p.canvas != e) {
        return move_box(w, e, &p, a.translation.into());
    }
    let parent = w.get::<Parent>(e).map(|p| p.entity).filter(|p| w.contains(*p));
    let local = parent.map_or(a, |p| world_affine(w, p).inverse() * a);
    if let Some(t) = w.get_mut::<Transform>(e) {
        (t.scale, t.rotation, t.position) = local.to_scale_rotation_translation();
    }
}

/// Updates `GlobalTransform`. Does nothing for chunks whose transforms did not change.
pub fn propagate_transforms(w: &mut World, seen: &mut u32) {
    let missing: Vec<Entity> = w.query::<(Entity, &Transform)>().without::<GlobalTransform>().iter().map(|(e, _)| e).collect();
    for e in missing {
        w.insert(e, GlobalTransform::default());
    }
    let since = std::mem::replace(seen, w.version());
    // Reads happen before this system's own writes, which touch only GlobalTransform.
    let dirty = w.changed_since::<Transform>(since) || w.changed_since::<Parent>(since);
    w.advance();
    if !dirty {
        return;
    }
    w.query_mut::<(&Transform, &mut GlobalTransform)>()
        .without::<Parent>()
        .changed::<Transform>(since)
        .par_for_each(|(t, g)| *g = GlobalTransform::from_affine(t.affine()));
    // A parent anywhere above may have moved, so recompute all children.
    let children: Vec<Entity> = w.query::<(Entity, &Transform)>().with::<Parent>().iter().map(|(e, _)| e).collect();
    for e in children {
        let g = GlobalTransform::from_affine(world_affine(w, e));
        if w.get::<GlobalTransform>(e) != Some(&g) {
            w.insert(e, g);
        }
    }
}
