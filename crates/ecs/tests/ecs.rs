use dumb_ecs::*;
use std::{alloc::Layout, collections::HashMap};

component! {
    pub struct A { pub v: u32 = 7 }
    pub struct B { pub x: f32 = 1.0, pub on: bool = true }
    pub struct Tag {}
    transient pub struct Tmp { pub e: Entity = Entity::NONE }
}

/// Miri is thousands of times slower, and needs each kind of access only a few times.
const fn size(normal: u32, miri: u32) -> u32 {
    if cfg!(miri) { miri } else { normal }
}

#[test]
fn spawn_query_despawn() {
    let mut w = World::new();
    let es: Vec<_> = (0..5000).map(|i| if i % 2 == 0 { w.spawn(A { v: i }) } else { w.spawn((A { v: i }, B::default())) }).collect();
    assert_eq!(w.query::<&A>().count(), 5000);
    assert_eq!(w.query::<&A>().without::<B>().count(), 2500);
    assert_eq!(w.query::<(&A, Option<&B>)>().iter().filter(|(_, b)| b.is_some()).count(), 2500);
    assert_eq!(w.query::<&A>().with::<Tag>().count(), 0);
    for (i, e) in es.iter().enumerate().filter(|(i, _)| i % 3 == 0) {
        assert!(w.despawn(*e), "{i}");
        assert!(!w.despawn(*e));
    }
    for (i, e) in es.iter().enumerate() {
        assert_eq!(w.get::<A>(*e).map(|a| a.v), (i % 3 != 0).then_some(i as u32));
    }
    let reused = w.spawn(Tag {});
    assert!(es.iter().all(|e| *e != reused));
}

/// Random operations checked against a plain HashMap, with snapshots taken and restored.
#[test]
fn fuzz_against_model() {
    let mut w = World::new();
    type Model = HashMap<Entity, (Option<u32>, Option<f32>, bool)>;
    let mut m: Model = HashMap::new();
    let mut saved: Vec<(Snapshot, Model)> = vec![];
    let mut s = 0x1234_5678_9abc_def0u64;
    let mut rnd = move || { s ^= s << 13; s ^= s >> 7; s ^= s << 17; s };
    let steps = size(60_000, 4000);
    for step in 0..steps {
        let r = rnd();
        let pick = |m: &Model, n: u64| { let mut k: Vec<_> = m.keys().copied().collect(); k.sort(); (!k.is_empty()).then(|| k[n as usize % k.len()]) };
        match r % 16 {
            0..=6 if m.len() < size(300, 30) as usize => { let e = w.spawn((A { v: step }, B { x: step as f32, on: true })); m.insert(e, (Some(step), Some(step as f32), false)); }
            7 | 8 => if let Some(e) = pick(&m, r >> 8) { w.despawn(e); m.remove(&e); },
            9 | 10 => if let Some(e) = pick(&m, r >> 8) { w.remove::<A>(e); m.get_mut(&e).unwrap().0 = None; },
            11 => if let Some(e) = pick(&m, r >> 8) { w.insert(e, A { v: step }); m.get_mut(&e).unwrap().0 = Some(step); },
            12 => if let Some(e) = pick(&m, r >> 8) { w.insert(e, Tag {}); m.get_mut(&e).unwrap().2 = true; },
            13 => { for b in w.query_mut::<&mut B>() { b.x += 1.0; } for v in m.values_mut() { if let Some(x) = &mut v.1 { *x += 1.0 } } }
            14 if r >> 8 & 31 == 0 => saved.push((w.snapshot(), m.clone())),
            15 if r >> 8 & 31 == 0 && !saved.is_empty() => { let (sn, mo) = saved[(r >> 20) as usize % saved.len()].clone(); w.restore(&sn); m = mo; }
            _ => {}
        }
        if step % 500 == 0 || step == steps - 1 {
            assert_eq!(w.len(), m.len());
            for (e, a, b, t) in w.query::<(Entity, Option<&A>, Option<&B>, Option<&Tag>)>() {
                assert_eq!((a.map(|a| a.v), b.map(|b| b.x), t.is_some()), m[&e], "step {step}");
            }
        }
    }
    assert!(saved.len() > 5);
}

#[test]
fn renamed_strings_keep_their_handles() {
    let mut w = World::new();
    let (a, other) = (w.intern("a"), w.intern("other"));
    w.rename_str("a", "b");
    assert_eq!((w.intern("b"), w.str(a), w.str(other)), (a, "b", "other"));
    assert_ne!(w.intern("a"), a);
    w.rename_str("b", "a"); // and back, though someone asked for the old name in between
    assert_eq!((w.intern("a"), w.str(a)), (a, "a"));
    w.rename_str("unknown", "c");
    assert_ne!(w.intern("c"), a);
}

#[test]
fn snapshot_shares_until_written() {
    let mut w = World::new();
    let es: Vec<_> = (0..size(100_000, 2000)).map(|v| w.spawn((A { v }, B::default()))).collect();
    assert_eq!(w.stats().shared_chunks, 0);
    let s = w.snapshot();
    let n = w.stats().chunks;
    assert_eq!(w.stats().shared_chunks, n);
    w.get_mut::<A>(es[0]).unwrap().v = 99;
    assert_eq!(w.stats().shared_chunks, n - 1, "one write copies one chunk");
    w.restore(&s);
    assert_eq!(w.get::<A>(es[0]).unwrap().v, 0);
}

#[test]
fn change_detection() {
    let mut w = World::new();
    let e = w.spawn((A::default(), B::default()));
    let v = w.version();
    assert!(!w.changed_since::<A>(v));
    let snap = w.snapshot();
    w.advance();
    w.get_mut::<A>(e).unwrap().v = 1;
    assert!(w.changed_since::<A>(v) && !w.changed_since::<B>(v));
    assert_eq!(w.query::<&A>().changed::<A>(v).count(), 1);
    assert_eq!(w.query::<&A>().changed::<B>(v).count(), 0);
    let v = w.version();
    w.restore(&snap);
    assert!(w.changed_since::<A>(v), "restoring counts as a change");
}

#[test]
fn parallel_matches_serial() {
    // Several chunks, also in Miri.
    let (n, times) = (size(200_000, 4000), size(50, 3));
    let mut w = World::new();
    for v in 0..n { w.spawn(A { v }); }
    for _ in 0..times { w.query_mut::<&mut A>().par_for_each(|a| a.v += 1); }
    let sum: u64 = w.query::<&A>().iter().map(|a| a.v as u64).sum();
    assert_eq!(sum, (0..n as u64).sum::<u64>() + (n * times) as u64);
}

#[test]
#[should_panic(expected = "mutably more than once")]
fn aliasing_is_rejected() {
    World::new().query_mut::<(&mut A, &A)>().count();
}

#[test]
fn hot_reload_migrates_fields() {
    let mut w = World::new();
    let e = w.spawn((A { v: 42 }, Tag {}));
    static F: [FieldInfo; 2] = [
        FieldInfo { name: "added", kind: FieldKind::F32, offset: 0 },
        FieldInfo { name: "v", kind: FieldKind::U32, offset: 4 },
    ];
    let id = w.register_info(ComponentInfo { name: "A", module: "", layout: Layout::from_size_align(8, 4).unwrap(), fields: &F, default: vec![0, 0, 128, 63, 0, 0, 0, 0].into(), transient: false });
    let b = w.get_raw(e, id).unwrap();
    assert_eq!(f32::from_ne_bytes(b[..4].try_into().unwrap()), 1.0);
    assert_eq!(u32::from_ne_bytes(b[4..].try_into().unwrap()), 42);
    assert!(w.has::<Tag>(e));
}

#[test]
fn small_archetypes_are_small() {
    let mut w = World::new();
    w.spawn(A::default());
    assert!(w.stats().chunk_bytes <= 256, "{:?}", w.stats());
}

#[test]
fn resources() {
    let mut w = World::new();
    w.insert_resource(String::from("hi"));
    w.with_resource::<String, _>(|w, s| { s.push('!'); w.spawn(A::default()); });
    assert_eq!(w.resource::<String>().unwrap(), "hi!");
    assert!(w.resource::<Vec<u8>>().is_none());
}

#[test]
fn clear_invalidates_handles() {
    let mut w = World::new();
    let e = w.spawn(A::default());
    w.clear();
    assert!(!w.contains(e) && w.is_empty());
    assert_ne!(w.spawn(A::default()), e);
}

#[test]
fn snapshots_from_before_a_layout_change_are_refused() {
    let mut w = World::new();
    let info = |fields: &'static [FieldInfo], size| ComponentInfo {
        name: "Reloaded", module: "",
        layout: std::alloc::Layout::from_size_align(size, 4).unwrap(),
        fields,
        default: vec![0; size].into(),
        transient: false,
    };
    const A: FieldInfo = FieldInfo { name: "a", kind: FieldKind::U32, offset: 0 };
    const B: FieldInfo = FieldInfo { name: "b", kind: FieldKind::U32, offset: 4 };
    let id = w.register_info(info(&[A], 4));
    let e = w.spawn_ids(&[id]);
    w.get_raw_mut(e, id).unwrap().copy_from_slice(&7u32.to_ne_bytes());
    let old = w.snapshot();
    w.register_info(info(&[A, B], 8));
    assert!(!w.restore(&old));
    assert_eq!(w.get_raw(e, id).unwrap()[..4], 7u32.to_ne_bytes());
    let new = w.snapshot();
    w.despawn(e);
    assert!(w.restore(&new) && w.contains(e));
}

mod combat {
    dumb_ecs::component! {
        pub struct Plain { pub a: f32 = 0.0 }
        namespace combat;
        /// Same name as another component, told apart by the namespace.
        pub struct A { pub hp: i32 = 7 }
        transient pub struct Hot {}
        namespace studio::ui;
        pub struct A2 { pub x: f32 = 1.0 }
    }
}

#[test]
fn namespaces_keep_equal_names_apart() {
    use dumb_ecs::Component;
    assert_eq!([combat::Plain::NAME, combat::A::NAME, combat::Hot::NAME, combat::A2::NAME], ["Plain", "combat::A", "combat::Hot", "studio::ui::A2"]);
    let mut w = World::new();
    let e = w.spawn((A::default(), combat::A::default()));
    assert_ne!(w.id_of::<A>(), w.id_of::<combat::A>());
    assert_eq!(w.get::<combat::A>(e).unwrap().hp, 7);
    assert_eq!(w.info(w.id_by_name("combat::A").unwrap()).split_name(), ("combat", "A"));
    for bad in ["", "a::", "::a", "a b", "a.b", "-a", "%1", "a:b", "1a"] {
        assert!(!dumb_ecs::valid_name(bad), "{bad:?}");
    }
}

#[test]
fn visiting_copes_with_anything() {
    let mut w = World::new();
    let es: Vec<_> = (0..1500).map(|v| if v % 2 == 0 { w.spawn(A { v }) } else { w.spawn((A { v }, B::default(), Tag {})) }).collect();
    let snap = w.snapshot();

    // Nothing changes, so nothing is written, and only what changes is.
    w.advance();
    let since = w.version() - 1;
    w.visit::<A, B, Tag>(false, |_, _, a, b| (a, b));
    assert!(!w.changed_since::<A>(since) && !w.changed_since::<B>(since));
    let mut n = 0;
    w.visit::<A, B, Tag>(true, |_, _, a, b| { n += 1; (A { v: a.v + 1 }, b) });
    assert!(n == 750 && w.changed_since::<A>(since) && !w.changed_since::<B>(since));
    assert!(es.iter().enumerate().all(|(i, e)| w.get::<A>(*e).unwrap().v == i as u32 + (i % 2) as u32));
    assert!(w.restore(&snap));
    assert_eq!(w.get::<A>(es[1]).unwrap().v, 1, "the snapshot was not written to");

    // Entities go, come, move and change while being visited. Everyone left still gets their own turn.
    let mut seen = vec![];
    w.visit::<A, B, Tag>(false, |w, e, a, b| {
        assert_eq!(w.get::<A>(e), Some(&a));
        assert_eq!(es[a.v as usize], e);
        seen.push(e);
        match a.v % 50 {
            7 => _ = w.despawn(es[(a.v + 2) as usize]),
            10 => _ = w.despawn(e),
            20 => _ = w.remove::<A>(e),
            30 => _ = w.insert(e, Tmp::default()),
            40 => _ = w.spawn(A { v: 0 }),
            _ => {}
        }
        (a, B { x: a.v as f32, ..b })
    });
    assert_eq!(seen.len(), 1500 - 30);
    for e in &seen {
        let (a, b) = (w.get::<A>(*e), w.get::<B>(*e));
        assert!(a.is_none() || b.unwrap().x == a.unwrap().v as f32 );
    }

    // Even another world, with other ids for the same components.
    w.restore(&snap);
    let mut other = Some(World::new());
    other.as_mut().unwrap().spawn((B::default(), Tag {}));
    let mut n = 0;
    w.visit::<A, B, Tag>(false, |w, _, a, b| {
        if let Some(o) = other.take() { *w = o }
        n += 1;
        (A { v: a.v + 1 }, b)
    });
    assert_eq!((n, w.len()), (1, 1));
}
