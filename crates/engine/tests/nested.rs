//! Scenes placed in scenes.

use dumb_engine::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

type Files = Arc<Mutex<HashMap<String, String>>>;

/// tree.scene holds a trunk (1) with a leaf (2) aiming at it, and a lamp (3). forest.scene places it twice.
fn setup() -> (World, Files) {
    let f: Files = Default::default();
    let put = |n: &str, t: &str| f.lock().unwrap().insert(n.into(), format!("dumbscene 1\n{t}"));
    put("tree.scene", "@1\nName value=\"Trunk\"\nTransform position=0,1,0\n@2\nName value=\"Leaf\"\nTransform position=0,2,0\nParent entity=@1\nAim at=@1\n@3\nName value=\"Lamp\"\nTransform\nLight intensity=2\n");
    put("forest.scene", "@4\nTransform\nSceneInstance scene=\"tree.scene\"\n%1 Transform scale=2,2,2\n@5\nTransform position=9,0,0\nSceneInstance scene=\"tree.scene\"\n");
    (world(&f), f)
}
component! { pub struct Aim { pub at: Entity = Entity::NONE } }
component! {
    namespace studio::combat;
    pub struct Health { pub hp: f32 = 10.0 }
}
fn world(f: &Files) -> World {
    let (mut w, f) = (App::new().world, f.clone());
    w.register::<Aim>();
    w.register::<Health>();
    w.insert_resource(AssetSource(Arc::new(move |p| f.lock().unwrap().get(p).map(|s| s.clone().into_bytes()))));
    w
}
fn open(f: &Files, text: &str) -> (World, Vec<Entity>) {
    let mut w = world(f);
    let (es, warn) = load_scene(&mut w, &format!("dumbscene 1\n{text}")).unwrap();
    assert!(warn.is_empty(), "{warn:?}");
    instantiate_scenes(&mut w);
    (w, es)
}
fn at(w: &World, root: Entity, path: &[u32]) -> Entity {
    path.iter().fold(root, |p, id| w.query::<(Entity, &Generated)>().iter().find(|(_, g)| g.instance == p && g.source == *id).expect("no such entity").0)
}

#[test]
fn contents_appear_and_are_not_saved() {
    let (_, f) = setup();
    let src = "@7\nTransform\nSceneInstance scene=\"forest.scene\"\n";
    let (w, es) = open(&f, src);
    assert_eq!(w.len(), 1 + 2 + 6);
    assert_eq!(w.get::<Transform>(at(&w, es[0], &[4, 1])).unwrap().scale, Vec3::splat(2.0), "the forest changes its first tree");
    assert_eq!(w.get::<Transform>(at(&w, es[0], &[5, 1])).unwrap().scale, Vec3::ONE);
    let leaf = at(&w, es[0], &[5, 2]);
    assert_eq!(w.get::<Aim>(leaf).unwrap().at, at(&w, es[0], &[5, 1]));
    assert_eq!(save_scene(&w, None), format!("dumbscene 1\n{src}"));
}

#[test]
fn changes_inside_are_saved_as_differences() {
    let (_, f) = setup();
    let (mut w, es) = open(&f, "@7\nTransform\nSceneInstance scene=\"forest.scene\"\n@9\nTransform\n");
    let (a, b) = (at(&w, es[0], &[4, 1]), at(&w, es[0], &[5, 3]));
    w.get_mut::<Transform>(a).unwrap().scale = Vec3::ONE; // back to the default, but not the forest's value
    w.insert(b, Health { hp: 3.0 });
    w.remove::<Light>(b);
    w.despawn_tree(at(&w, es[0], &[4, 3]));
    let new = w.spawn((Transform::default(), Parent { entity: a }, Aim { at: b }));
    w.insert(es[1], Aim { at: a });
    let leaf = at(&w, es[0], &[5, 2]);
    w.insert(leaf, Aim { at: es[1] });
    let text = save_scene(&w, None);
    for l in ["%4%1 Transform scale=1,1,1", "%5%3 studio::combat::Health hp=3", "%5%3 -Light", "%4%3 -", "Aim at=@7%4%1", "Aim at=@7%5%3", "Parent entity=@7%4%1", "%5%2 Aim at=@9"] {
        assert!(text.lines().any(|x| x == l), "{l:?} missing in\n{text}");
    }
    assert_eq!(text.matches('\n').count(), 1 + 3 + 5 + 3 + 4, "nothing else is written:\n{text}");

    let mut w2 = world(&f);
    let (es2, _) = load_scene(&mut w2, &text).unwrap();
    instantiate_scenes(&mut w2);
    assert_eq!(save_scene(&w2, None), text);
    assert_eq!(w2.len(), w.len());
    assert_eq!(w2.get::<Aim>(es2[1]).unwrap().at, at(&w2, es2[0], &[4, 1]));
    assert_eq!(w2.children(at(&w2, es2[0], &[4, 1])).len(), 2);
    assert!(w.contains(new));
}

#[test]
fn changing_the_source_keeps_the_changes() {
    let (_, f) = setup();
    let (mut w, es) = open(&f, "@7\nTransform\nSceneInstance scene=\"tree.scene\"\n@9\nAim at=@7%1\n");
    w.get_mut::<Transform>(at(&w, es[0], &[1])).unwrap().scale.x = 5.0;
    w.insert(at(&w, es[0], &[3]), Health { hp: 1.0 });
    // The trunk moves up; the lamp is gone, and with it what we changed about it.
    f.lock().unwrap().insert("tree.scene".into(), "dumbscene 1\n@1\nTransform position=0,7,0\n@8\nTransform\n".into());
    refresh_instances(&mut w, SceneTexts::default());
    let trunk = at(&w, es[0], &[1]);
    let t = w.get::<Transform>(trunk).unwrap();
    assert_eq!((t.position.y, t.scale.x), (7.0, 5.0));
    assert_eq!(w.get::<Aim>(es[1]).unwrap().at, trunk);
    assert_eq!(w.len(), 4);
    assert!(save_scene(&w, None).contains("%3 studio::combat::Health hp=1"), "kept for when the lamp comes back");
}

#[test]
fn missing_files_lose_nothing() {
    let (_, f) = setup();
    let src = "dumbscene 1\n@7\nTransform\nSceneInstance scene=\"gone.scene\"\n%1 Transform scale=2,2,2\n%1%4 -\n@9\nTransform\nAim at=@7%1\n";
    let mut w = world(&f);
    load_scene(&mut w, src).unwrap();
    instantiate_scenes(&mut w);
    let once = save_scene(&w, None);
    assert!(once.contains("%1 Transform scale=2,2,2\n%1%4 -\n") && once.contains("Aim at=@7%1"), "{once}");
}

#[test]
fn a_scene_inside_itself_stops() {
    let (_, f) = setup();
    f.lock().unwrap().insert("loop.scene".into(), "dumbscene 1\n@1\nTransform\nSceneInstance scene=\"loop.scene\"\n".into());
    let (mut w, _) = open(&f, "@1\nSceneInstance scene=\"loop.scene\"\n");
    assert_eq!(w.len(), 2);
    assert!(scene_contains(&mut w, "forest.scene", "tree.scene") && !scene_contains(&mut w, "tree.scene", "forest.scene"));
}

#[test]
fn overrides_are_known_and_can_be_reverted() {
    let (_, f) = setup();
    let (mut w, es) = open(&f, "@7\nTransform\nSceneInstance scene=\"forest.scene\"\n");
    let base = Baseline::new(&w, "forest.scene").unwrap();
    let (e, t) = (at(&w, es[0], &[4, 1]), w.id_of::<Transform>().unwrap());
    assert_eq!(overridden(&w, &base, e, t), Some(vec![]));
    w.get_mut::<Transform>(e).unwrap().position.x = 4.0;
    assert_eq!(overridden(&w, &base, e, t), Some(vec!["position"]));
    revert(&mut w, &base, e, t);
    assert_eq!(*w.get::<Transform>(e).unwrap(), Transform::at(0.0, 1.0, 0.0).with_scale(Vec3::splat(2.0)));
    let (leaf, aim) = (at(&w, es[0], &[5, 2]), w.id_of::<Aim>().unwrap());
    w.insert(leaf, Aim::default());
    revert(&mut w, &base, leaf, aim);
    assert_eq!(w.get::<Aim>(leaf).unwrap().at, at(&w, es[0], &[5, 1]));
}

#[test]
fn making_local_and_copying_parts() {
    let (_, f) = setup();
    let (mut w, es) = open(&f, "@7\nTransform\nSceneInstance scene=\"forest.scene\"\n");
    let tree = at(&w, es[0], &[4]);
    let part = save_scene(&w, Some(&[at(&w, es[0], &[5, 1]), at(&w, es[0], &[5, 2])]));
    assert!(part.contains("\"Leaf\"") && part.contains("Aim at=@1") && !part.contains('%'), "{part}");
    make_local(&mut w, es[0]);
    assert!(!w.has::<Generated>(tree) && w.has::<SceneInstance>(tree));
    let text = save_scene(&w, None);
    assert!(text.contains("%1 Transform scale=2,2,2"), "what the forest changed about its tree stays:\n{text}");
    w.instantiate("tree.scene", Transform::default());
    assert_eq!(w.len(), 9 + 4);
}

#[test]
fn ids_stay_put() {
    let (_, f) = setup();
    let (mut w, es) = open(&f, "@40\nTransform\n@2\nTransform\n@9\nTransform\n");
    w.despawn(es[1]);
    let new = w.spawn(Transform::default());
    assign_scene_ids(&mut w);
    let text = save_scene(&w, None);
    assert!(text.contains("@40\n") && text.contains("@9\n") && !text.contains("@2\n"), "{text}");
    let id = w.get::<SceneId>(new).unwrap().id;
    assert!(![0, 2, 9, 40].contains(&id));
    // Pasting next to the original gives new ids.
    load_scene(&mut w, &text).unwrap();
    assign_scene_ids(&mut w);
    let mut ids: Vec<u32> = w.query::<&SceneId>().iter().map(|i| i.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 6);
}
