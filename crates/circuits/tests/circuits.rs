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
