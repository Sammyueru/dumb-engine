use dumb_circuits::*;
use dumb_engine::*;
use std::sync::{Arc, Mutex};

component! { pub struct Health { pub hp: i32 = 10, pub ratio: f32 = 0.5 } }

struct Rig { app: App, file: Arc<Mutex<String>>, e: Entity }

fn rig(src: &str) -> Rig {
    let mut app = App::new();
    app.register::<Health>();
    install(&mut app);
    let file = Arc::new(Mutex::new(format!("dumbcircuit 1\n{src}")));
    let f = file.clone();
    app.world.insert_resource(AssetSource(std::sync::Arc::new(move |_| Some(f.lock().unwrap().clone().into_bytes()))));
    let graph = app.world.asset("a.circuit");
    let e = app.world.spawn((Circuit { graph, ..Default::default() }, Transform::default(), Health::default()));
    Rig { app, file, e }
}
impl Rig {
    fn step(&mut self, n: u32) { for _ in 0..n { self.app.update(0.1, true); } }
    fn log(&self) -> Vec<String> { self.app.world.resource::<Log>().unwrap().lines.iter().map(|l| l.1.clone()).collect() }
}

#[test]
fn loop_and_component_access() {
    let mut r = rig("chip 1 event.start 0,0\nchip 2 flow.for 0,0 count=5\nchip 3 get:Health.hp 0,0\nchip 4 math.add 0,0\nchip 5 set:Health.hp 0,0\nchip 6 debug.log 0,0\n\
        wire 1.then 2.run\nwire 2.body 5.run\nwire 3.value 4.a\nwire 2.index 4.b\nwire 4.out 5.value\nwire 2.done 6.run\nwire 3.value 6.value\n");
    r.step(3);
    assert_eq!(r.app.world.get::<Health>(r.e).unwrap().hp, 20);
    assert_eq!(r.log(), ["20"]);
}

#[test]
fn branches_vars_and_order() {
    let mut r = rig("var n Int 0\nchip 1 event.update 0,0\nchip 2 var.get:n 0,0\nchip 3 math.add 0,0 b=1\nchip 4 var.set:n 0,0\n\
        chip 5 logic.greater 0,0 b=2\nchip 6 flow.if 0,0\nchip 7 debug.log 0,0 value=\"big\"\nchip 8 debug.log 0,50 value=\"small\"\nchip 9 debug.log 0,10 value=\"second\"\n\
        wire 1.then 4.run\nwire 2.value 3.a\nwire 3.out 4.value\nwire 4.then 6.run\nwire 2.value 5.a\nwire 5.out 6.condition\nwire 6.then 9.run\nwire 6.then 7.run\nwire 6.else 8.run\n");
    r.step(3);
    assert_eq!(r.log(), ["small", "small", "big", "second"]);
}

#[test]
fn delay_signal_key() {
    let mut r = rig("chip 1 event.key 0,0 key=\"space\"\nchip 2 flow.delay 0,0 seconds=0.35\nchip 3 signal.send 0,0 name=\"boom\"\nchip 4 event.signal 0,0 name=\"boom\"\nchip 5 debug.log 0,0 value=\"got it\"\n\
        wire 1.pressed 2.run\nwire 2.then 3.run\nwire 4.then 5.run\n");
    r.step(1);
    r.app.world.resource_mut::<Input>().unwrap().keys.set(Key::Space as u32, true);
    r.step(3);
    assert!(r.log().is_empty());
    r.step(3);
    assert_eq!(r.log(), ["got it"]);
}

#[test]
fn hot_reload_keeps_variables() {
    let src = "var n Int 0\nchip 1 event.update 0,0\nchip 2 var.get:n 0,0\nchip 3 math.add 0,0 b=1\nchip 4 var.set:n 0,0\nwire 1.then 4.run\nwire 2.value 3.a\nwire 3.out 4.value\n";
    let mut r = rig(src);
    r.step(4);
    *r.file.lock().unwrap() = format!("dumbcircuit 1\n{src}chip 9 debug.log 0,0\nwire 4.then 9.run\nwire 2.value 9.value\n");
    reload(&mut r.app.world, "a.circuit");
    r.step(1);
    assert_eq!(r.log(), ["5"]);
}

#[test]
fn arithmetic_on_all_kinds_of_numbers() {
    for (chip, a, b, want) in [
        ("add", "Int 2147483647", "Int 1", "-2147483648"),
        ("subtract", "Int 5", "Float 0.5", "4.5"),
        ("subtract", "Float 5", "Float 0.5", "4.5"),
        ("add", "Vec3 1,2,3", "Vec3 1,1,1", "(2, 3, 4)"),
        ("multiply", "Vec3 1,2,3", "Float 2", "(2, 4, 6)"),
        ("multiply", "Float 2", "Vec3 1,2,3", "(2, 4, 6)"),
        ("divide", "Int 7", "Int 2", "3"),
        ("divide", "Int 7", "Int 0", "0"),
        ("divide", "Float 7", "Float 0", "0"),
    ] {
        let mut r = rig(&format!("var a {a}\nvar b {b}\nchip 1 event.start 0,0\nchip 2 var.get:a 0,0\nchip 3 var.get:b 0,0\nchip 4 math.{chip} 0,0\nchip 5 debug.log 0,0\n\
            wire 1.then 5.run\nwire 2.value 4.a\nwire 3.value 4.b\nwire 4.out 5.value\n"));
        r.step(1);
        assert_eq!(r.log(), [want], "{a} {chip} {b}");
    }
}

#[test]
fn fields_can_move_while_running() {
    let mut r = rig("chip 1 event.update 0,0\nchip 2 get:Health.hp 0,0\nchip 3 math.add 0,0 b=1\nchip 4 set:Health.hp 0,0\nwire 1.then 4.run\nwire 2.value 3.a\nwire 3.out 4.value\n");
    r.step(2);
    let w = &mut r.app.world;
    let id = w.id_by_name("Health").unwrap();
    let mut info = w.info(id).clone();
    let hp = *info.field("hp").unwrap();
    // As after a reload, with another field in the place where `hp` was.
    info.layout = std::alloc::Layout::from_size_align(8, 4).unwrap();
    info.fields = vec![FieldInfo { name: "shield", offset: 0, ..hp }, FieldInfo { offset: 4, ..hp }].leak();
    info.default = vec![0; 8].into();
    w.register_info(info);
    r.step(3);
    let b = r.app.world.get_raw(r.e, id).unwrap();
    assert_eq!([&b[..4], &b[4..]].map(|b| i32::from_ne_bytes(b.try_into().unwrap())), [0, 15]);
}

/// Counts up every frame, and shows it.
const COUNT: &str = "var n Int 0\nchip 1 event.update 0,0\nchip 2 var.get:n 0,0\nchip 3 math.add 0,0 b=1\nchip 4 var.set:n 0,0\nchip 5 debug.log 0,0\n\
    wire 1.then 4.run\nwire 2.value 3.a\nwire 3.out 4.value\nwire 4.then 5.run\nwire 2.value 5.value\n";

#[test]
fn events_run_in_order() {
    let mut src = "chip 20 get:Health.hp 0,0\nchip 21 event.start 0,0\nchip 22 flow.delay 0,0 seconds=0.05\nwire 21.then 22.run\n".to_string();
    // Drawn in another order than they run in.
    for (i, (event, out)) in [("event.update", "then"), ("event.message", "then"), ("event.signal", "then"), ("event.key", "pressed"), ("event.collision", "began"), ("event.start", "then")].iter().enumerate() {
        let (name, extra) = (&event[6..], match i { 1 | 2 => " name=\"x\"", 3 => " key=\"space\"", _ => "" });
        src += &format!("chip {0} {event} 0,0{extra}\nchip {1} text.join 0,0 a=\"{name} \"\nchip {2} debug.log 0,0\nwire {0}.{out} {2}.run\nwire 20.value {1}.b\nwire {1}.out {2}.value\n", 30 + i, 40 + i, 50 + i);
    }
    src += "chip 60 debug.log 0,0 value=\"delay\"\nwire 22.then 60.run\nchip 61 signal.send 0,50 name=\"x\"\nwire 30.then 61.run\n";
    let mut r = rig(&src);
    let graph = r.app.world.asset("a.circuit");
    let other = r.app.world.spawn((Circuit { graph, ..Default::default() }, Health { hp: 20, ..Default::default() }));
    r.step(1);
    let two = |names: &[&str]| -> Vec<String> { ["10", "20"].iter().flat_map(|hp| names.iter().map(move |n| if *n == "delay" { n.to_string() } else { format!("{n} {hp}") })).collect() };
    // Both send a signal, and both get each of them, after everything else.
    let signals = ["signal 10", "signal 20"].repeat(2);
    assert_eq!(r.log(), [two(&["start", "update"]), signals.iter().map(|s| s.to_string()).collect()].concat());

    let w = &mut r.app.world;
    w.resource_mut::<Log>().unwrap().lines.clear();
    w.resource_mut::<Input>().unwrap().keys.set(Key::Space as u32, true);
    let data = Value::Int(1).to_bytes(w);
    w.net_mut().received.push(NetMessage { from: 1, name: "x".into(), data });
    let (a, b) = (r.e, other);
    r.app.add_system(Stage::PreUpdate, "hit", move |w| w.resource_mut::<Collisions>().unwrap().began.push(Collision { a, b, sensor: false }));
    // `update` starts with empty collisions, and physics fills them in the fixed steps after this.
    r.app.schedule.run(Stage::PreUpdate, &mut r.app.world, true);
    let mut t = r.app.world.time();
    t.elapsed += 0.1;
    r.app.world.insert_resource(t);
    r.app.schedule.run(Stage::Update, &mut r.app.world, true);
    assert_eq!(r.log(), [two(&["delay", "collision", "key", "message", "update"]), signals.iter().map(|s| s.to_string()).collect()].concat());
}

#[test]
fn disabled_circuits_continue_and_new_ones_start_fresh() {
    let mut r = rig(COUNT);
    let enable = |r: &mut Rig, on| r.app.world.get_mut::<Circuit>(r.e).unwrap().enabled = on;
    r.step(2);
    enable(&mut r, false);
    r.step(2);
    enable(&mut r, true);
    r.step(1);
    assert_eq!(r.log(), ["1", "2", "3"]);
    // The file has the same text, but it is another circuit.
    let graph = r.app.world.asset("b.circuit");
    r.app.world.get_mut::<Circuit>(r.e).unwrap().graph = graph;
    r.step(2);
    assert_eq!(r.log()[3..], ["1", "2"]);
    let c = *r.app.world.get::<Circuit>(r.e).unwrap();
    r.app.world.remove::<Circuit>(r.e);
    r.step(1);
    r.app.world.insert(r.e, c);
    r.step(1);
    assert_eq!(r.log()[5..], ["1"]);
}

#[test]
fn reload_changes_what_it_should() {
    let mut r = rig("garbage");
    r.step(3);
    assert_eq!(r.log().len(), 1, "one message, not one per frame: {:?}", r.log());
    *r.file.lock().unwrap() = format!("dumbcircuit 1\n{COUNT}");
    r.step(1);
    assert_eq!(r.log().len(), 1);
    reload(&mut r.app.world, "a.circuit");
    r.step(2);
    assert_eq!(r.log()[1..], ["1", "2"]);
    // Another file does not matter, and one that is disabled gets the new code when it is back.
    reload(&mut r.app.world, "b.circuit");
    r.step(1);
    r.app.world.get_mut::<Circuit>(r.e).unwrap().enabled = false;
    *r.file.lock().unwrap() = format!("dumbcircuit 1\n{}", COUNT.replace("b=1", "b=10"));
    reload(&mut r.app.world, "a.circuit");
    r.step(1);
    r.app.world.get_mut::<Circuit>(r.e).unwrap().enabled = true;
    r.step(1);
    assert_eq!(r.log()[3..], ["3", "13"]);
}

#[test]
fn problems_are_reported_not_fatal() {
    for (src, want) in [
        ("chip 1 nope 0,0", "unknown chip"),
        ("chip 1 math.add 0,0\nchip 2 math.add 0,0\nchip 3 event.start 0,0\nchip 4 debug.log 0,0\nwire 1.out 2.a\nwire 2.out 1.a\nwire 3.then 4.run\nwire 1.out 4.value", "own output"),
        ("chip 1 event.start 0,0\nchip 2 math.add 0,0\nwire 1.then 2.a", "cannot connect"),
        ("chip 1 event.start 0,0\nchip 2 debug.log 0,0\nwire 1.then 2.run\nwire 2.then 2.run", "too long"),
        ("chip 1 event.key 0,0 key=\"zzz\"", "unknown key"),
        ("wire 1.a 2.b", "missing chip"),
        ("garbage", "cannot parse"),
        ("chip 1 math.clamp 0,0 x=abc", "cannot read"),
    ] {
        let mut r = rig(src);
        r.app.world.resource_mut::<Log>().unwrap().lines.clear();
        r.step(1);
        assert!(r.log().iter().any(|l| l.contains(want)), "{src}: {:?}", r.log().last());
    }
}

#[test]
fn custom_chips_and_roundtrip() {
    let src = "dumbcircuit 1\nvar v Vec3 1,2,3\nchip 1 event.start 0,-20\nchip 2 game.double 10,0 x=21\nchip 3 debug.log 20,0\nwire 1.then 3.run\nwire 2.out 3.value\n";
    assert_eq!(Graph::parse(src).unwrap().to_text(), src);
    let mut r = rig(src.strip_prefix("dumbcircuit 1\n").unwrap());
    r.app.add_chip(ChipDef::pure("game.double", &[("x", Value::Float(0.0))], &[("out", PinType::Float)], |_, i, o| o[0] = Value::Float(i[0].float() * 2.0)));
    r.step(1);
    assert_eq!(r.log(), ["42"]);
}

#[test]
fn every_palette_chip_compiles() {
    let mut r = rig("");
    let g = Graph { vars: vec![Var { name: "x".into(), ty: PinType::Float, initial: String::new() }], ..Default::default() };
    let lib = Library::new(&r.app.world);
    let all = lib.palette(&r.app.world, &g);
    assert!(all.len() > 150, "{}", all.len());
    for id in all {
        let c = lib.find(&r.app.world, &g, &id).unwrap_or_else(|| panic!("{id}"));
        let mut g = g.clone();
        let (s, n) = (g.add("event.start", [0.0; 2]), g.add(&id, [0.0; 2]));
        assert!(c.def.inputs.len() <= 16 && c.def.inputs.iter().all(|p| !p.name.contains(['.', ' ', '='])), "{id}");
        if c.def.inputs.first().is_some_and(|p| p.ty == PinType::Exec) { g.connect((s, "then"), (n, "run"), true); }
        if id == "event.key" { g.nodes.get_mut(&n).unwrap().literals.insert("key".into(), "\"a\"".into()); }
        if let Err(e) = compile(&mut r.app.world, &lib, &g) { panic!("{id}: {e:?}") }
    }
}

#[test]
fn messages_and_translations() {
    let mut r = rig("chip 1 event.message 0,0 name=\"hit\"\nchip 2 text.translate 0,0 key=\"coins\"\nchip 3 debug.log 0,0\nchip 4 net.send 0,0 name=\"hit\" value=3 to=2\n\
        wire 1.then 3.run\nwire 1.value 2.value\nwire 2.out 3.value\nwire 3.then 4.run\n");
    let mut l = Locales::default();
    l.add(Locale::parse("en", "coins = {n} coins\ncoins[one] = {n} coin").0);
    l.set("en");
    r.app.world.insert_resource(l);
    r.app.world.net_mut().status = NetStatus::Client;
    for (v, name) in [(Value::Int(1), "hit"), (Value::Int(5), "hit"), (Value::Int(9), "other")] {
        let data = v.to_bytes(&r.app.world);
        r.app.world.net_mut().received.push(NetMessage { from: 4, name: name.into(), data });
    }
    r.step(1);
    assert_eq!(r.log(), ["1 coin", "5 coins"]);
    assert_eq!(r.app.world.net().outbox, vec![(To::Peer(2), "hit".to_string(), vec![2, 3, 0, 0, 0]); 2]);
}

#[test]
fn every_chip_is_documented() {
    let docs = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/usr/chips.md")).unwrap();
    let missing: Vec<_> = Library::new(&App::new().world).chips.into_iter().chain(Library::shaders().chips).map(|c| c.def.id).filter(|id| !docs.contains(&format!("| `{id}` |"))).collect();
    assert!(missing.is_empty(), "add these to docs/usr/chips.md: {missing:?}");
}

#[test]
fn shader_problems_name_the_chip() {
    let mut w = App::new().world;
    let mut check = |src: &str| compile_shader(&mut w, &Graph::parse(&format!("dumbcircuit 1\n{src}")).unwrap()).map_err(|p| p.iter().map(|p| p.chip).collect::<Vec<_>>());
    let end = "chip 1 surface.output 0,0\n";
    assert_eq!(check(""), Err(vec![0]));
    assert_eq!(check(&format!("{end}chip 2 surface.output 0,0\n")), Err(vec![2]));
    assert_eq!(check(&format!("{end}chip 2 event.start 0,0\n")), Err(vec![2]));
    assert_eq!(check(&format!("{end}chip 2 get:Transform.position 0,0\n")), Err(vec![2]));
    assert_eq!(check(&format!("{end}chip 2 math.sin 0,0\nchip 3 math.sin 0,0\nwire 2.out 3.x\nwire 3.out 2.x\nwire 3.out 1.alpha\n")), Err(vec![3]));
    assert_eq!(check(&format!("{end}chip 2 math.sin 0,0 x=inf\nwire 2.out 1.alpha\n")), Err(vec![2]));
    assert_eq!(check(&format!("var a Str \"x\"\n{end}chip 2 var.get:a 0,0\nchip 3 math.sin 0,0\nwire 2.value 3.x\nwire 3.out 1.alpha\n")), Err(vec![2]));
    // The colour of the surface needs its texture, which is not there for moving it.
    let both = |to: &str| format!("{end}chip 2 surface.color 0,0\nwire 2.color 1.{to}\n");
    assert_eq!(check(&both("offset")), Err(vec![2]));
    let code = check(&both("color")).unwrap();
    assert!(code.contains("DISPLACES = false") && code.contains("TRANSPARENT = false"));
}

const TOWER: &str = "var floors Int 2\n\
    chip 1 event.body 0,0\nchip 2 model.group 0,0\nchip 3 var.get:floors 0,0\nchip 4 flow.for 0,0\nchip 5 vec.make 0,0\nchip 6 model.cylinder 0,0\n\
    chip 7 model.move 0,0\nchip 8 model.add 0,0\nchip 9 model.bone 0,0 name=\"Tower\"\nchip 10 model.add 0,0\nchip 11 math.random 0,0\nchip 12 get:Health.ratio 0,0\n\
    wire 1.then 2.run\nwire 2.body 4.run\nwire 3.value 4.count\nwire 4.index 5.y\nwire 11.out 5.x\nwire 12.value 6.radius\nwire 6.out 7.part\nwire 5.out 7.by\n\
    wire 4.body 8.run\nwire 7.out 8.part\nwire 2.solid 9.part\nwire 2.then 10.run\nwire 9.out 10.part\n";

impl Rig {
    fn model(&self) -> Option<Solid> {
        let w = &self.app.world;
        let m = w.get::<ModelMesh>(self.e)?;
        Some(w.resource::<Models>().unwrap().solid(w, w.str(m.mesh.0)).unwrap())
    }
    fn mesh(&self) -> (String, u32) {
        let w = &self.app.world;
        let path = w.str(w.get::<ModelMesh>(self.e).unwrap().mesh.0);
        (path.into(), w.resource::<Models>().unwrap().version(path).unwrap())
    }
}

#[test]
fn bodies_describe_models() {
    let mut r = rig(TOWER);
    // Not playing: models are there while editing too.
    r.app.update(0.0, false);
    let Some(Solid::Group(top)) = r.model() else { panic!("{:?}", r.log()) };
    let [Solid::Bone(name, floors)] = &top[..] else { panic!("{top:?}") };
    let Solid::Group(floors) = &**floors else { panic!("{floors:?}") };
    assert_eq!((name.as_str(), floors.len()), ("Tower", 2));
    let x = |s: &Solid| if let Solid::Transform(a, _) = s { a.translation } else { panic!("{s:?}") };
    assert!(x(&floors[0]).x != x(&floors[1]).x && x(&floors[1]).y == 1.0, "each floor has its own random number");

    // It stays the same one until something it reads changes, and the random numbers for others go on.
    let before = r.mesh();
    r.step(3);
    assert_eq!(r.mesh(), before);
    r.app.world.get_mut::<Health>(r.e).unwrap().ratio = 0.8;
    r.step(1);
    assert_ne!(r.mesh(), before);
    // A second entity shares it. An export finds it by what it is.
    let graph = r.app.world.asset("a.circuit");
    let twin = r.app.world.spawn((Circuit { graph, ..Default::default() }, Health { ratio: 0.8, ..Default::default() }));
    r.step(1);
    let w = &r.app.world;
    assert_eq!(w.get::<ModelMesh>(twin), w.get::<ModelMesh>(r.e));
    let baked = w.resource::<Models>().unwrap().baked_path(w, &r.mesh().0).unwrap();
    assert!(baked.len() == "model:".len() + 16, "{baked}");

    r.app.world.get_mut::<Circuit>(r.e).unwrap().enabled = false;
    r.step(1);
    assert!(r.model().is_none() && r.app.world.has::<ModelMesh>(twin));
    r.app.world.remove::<Circuit>(twin);
    r.step(1);
    assert!(!r.app.world.has::<ModelMesh>(twin));
    assert_eq!(r.log(), [""; 0]);
}

#[test]
fn bodies_see_variables_and_change_nothing() {
    // While playing, every frame adds a floor.
    let grow = "chip 20 event.update 0,0\nchip 21 math.add 0,0 b=1\nchip 22 var.set:floors 0,0\nwire 20.then 22.run\nwire 3.value 21.a\nwire 21.out 22.value\n";
    let mut r = rig(&format!("{TOWER}{grow}"));
    r.step(4);
    let text = format!("{:?}", r.model().unwrap());
    assert_eq!(text.matches("Lathe").count(), 2 + 3, "{text}");
    let bad = rig("chip 1 event.body 0,0\nchip 2 flow.if 0,0\nchip 3 entity.destroy 0,0\nwire 1.then 2.run\nwire 2.else 3.run\n");
    let mut w = bad.app.world;
    let lib = Library::new(&w);
    let g = Graph::parse("dumbcircuit 1\nchip 1 event.body 0,0\nchip 2 flow.if 0,0\nchip 3 entity.destroy 0,0\nwire 1.then 2.run\nwire 2.else 3.run\n").unwrap();
    let p = check(&mut w, &lib, &g);
    assert!(p.len() == 1 && p[0].chip == 3 && p[0].message.contains("event.body"), "{p:?}");
    // Doubling again and again does not fill the memory.
    let mut many = "chip 1 event.body 0,0\nchip 2 model.box 0,0\nchip 90 model.add 0,0\nwire 1.then 90.run\nwire 60.out 90.part\n".to_string();
    for i in 3..=60 {
        many += &format!("chip {i} model.join 0,0\n");
        ["a", "b", "c", "d"].iter().for_each(|p| many += &format!("wire {}.out {i}.{p}\n", i - 1));
    }
    let mut r = rig(&many);
    r.step(1);
    r.step(1);
    assert!(r.model().is_none() && r.log().len() == 1 && r.log()[0].contains("parts"), "{:?}", r.log());
}

#[test]
fn user_interface_events() {
    let mut r = rig("chip 1 event.click 0,0\nchip 2 debug.log 0,0 value=\"click\"\nchip 3 event.change 0,0\nchip 4 debug.log 0,0\nwire 1.then 2.run\nwire 3.then 4.run\nwire 3.value 4.value\n");
    let entity = r.app.world.spawn((Transform::default(), UiCanvas::default()));
    r.app.world.insert(r.e, Parent { entity });
    r.app.world.insert(r.e, UiBox::default());
    r.app.world.insert(r.e, UiToggle::default());
    r.step(1);
    for down in [true, false] {
        let i = r.app.world.resource_mut::<Input>().unwrap();
        (i.viewport, i.cursor) = (vec2(1280.0, 720.0), vec2(640.0, 360.0));
        i.mouse.set(0, down);
        r.step(1);
    }
    r.step(1);
    assert_eq!(r.log(), ["click", "true"]);
}
