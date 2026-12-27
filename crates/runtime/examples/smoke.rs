//! `cargo run -p dumb_runtime --example smoke [-- xr]`: a small physics scene without a project.
use dumb_engine::*;
use dumb_runtime::*;

fn main() {
    let mut app = new_app();
    let w = &mut app.world;
    let (cube, plane) = (w.asset("builtin:cube"), w.asset("builtin:plane"));
    w.spawn((Camera::default(), Transform::at(0.0, 2.5, 7.0).looking_at(Vec3::Y)));
    w.spawn((Light::default(), Transform::default().looking_at(vec3(1.0, -2.0, -1.0))));
    w.spawn((Transform::default().with_scale(vec3(20.0, 1.0, 20.0)), MeshRenderer { mesh: plane, ..Default::default() }));
    w.spawn((Transform::at(0.0, -0.5, 0.0), Collider { size: vec3(20.0, 1.0, 20.0), ..Default::default() }));
    for i in 0..60 {
        let p = Transform::at((i % 3) as f32 * 0.6 - 0.6, 1.0 + i as f32 * 0.6, (i % 2) as f32 * 0.3).with_scale(Vec3::splat(0.5));
        w.spawn((p, MeshRenderer { mesh: cube, color: Color::rgb(0.9, 0.4, 0.1), ..Default::default() }, Collider::default(), RigidBody::default(), Grabbable::default()));
    }
    let xr = std::env::args().any(|a| a == "xr");
    run(app, GameConfig { title: "Dumb Engine smoke test".into(), xr, ..Default::default() }, winit::event_loop::EventLoop::new().unwrap());
}
