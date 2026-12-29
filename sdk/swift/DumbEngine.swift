// Dumb Engine's Swift API. Compiled together with your game's sources into one module, so there is
// nothing to import. Your game defines `func setup(_ app: App)`.

import CDumb

#if canImport(Glibc)
import Glibc
#elseif canImport(Android)
import Android
#elseif canImport(Darwin)
import Darwin
#elseif canImport(ucrt)
import ucrt
#endif

nonisolated(unsafe) private var api: UnsafePointer<DumbApi>! = nil

@_cdecl("dumb_module_c")
public func dumbModuleEntry(_ table: UnsafePointer<DumbApi>, _ app: OpaquePointer) {
    api = table
    guard table.pointee.version == 4 else { return }
    setup(App(raw: app))
}

private func withStr<R>(_ s: String, _ f: (DumbStr) -> R) -> R {
    var s = s
    return s.withUTF8 { f(DumbStr(ptr: $0.baseAddress, len: $0.count)) }
}

// MARK: - Values (same layout as the engine's)

public struct Vec2: Equatable, BitwiseCopyable, Sendable {
    public var x: Float, y: Float
    public init(_ x: Float = 0, _ y: Float = 0) { self.x = x; self.y = y }
}

public struct Vec3: Equatable, BitwiseCopyable, Sendable {
    public var x: Float, y: Float, z: Float
    public init(_ x: Float = 0, _ y: Float = 0, _ z: Float = 0) { self.x = x; self.y = y; self.z = z }
    public static let zero = Vec3(), one = Vec3(1, 1, 1), up = Vec3(0, 1, 0), forward = Vec3(0, 0, -1), right = Vec3(1, 0, 0)
    public static func + (a: Vec3, b: Vec3) -> Vec3 { Vec3(a.x + b.x, a.y + b.y, a.z + b.z) }
    public static func - (a: Vec3, b: Vec3) -> Vec3 { Vec3(a.x - b.x, a.y - b.y, a.z - b.z) }
    public static func * (a: Vec3, k: Float) -> Vec3 { Vec3(a.x * k, a.y * k, a.z * k) }
    public static func += (a: inout Vec3, b: Vec3) { a = a + b }
    public static func -= (a: inout Vec3, b: Vec3) { a = a - b }
    public static prefix func - (a: Vec3) -> Vec3 { a * -1 }
    public func dot(_ b: Vec3) -> Float { x * b.x + y * b.y + z * b.z }
    public func cross(_ b: Vec3) -> Vec3 { Vec3(y * b.z - z * b.y, z * b.x - x * b.z, x * b.y - y * b.x) }
    public var length: Float { dot(self).squareRoot() }
    public var normalized: Vec3 { let l = length; return l > 0 ? self * (1 / l) : .zero }
}

public struct Quat: Equatable, BitwiseCopyable, Sendable {
    public var x: Float, y: Float, z: Float, w: Float
    public init(x: Float = 0, y: Float = 0, z: Float = 0, w: Float = 1) { self.x = x; self.y = y; self.z = z; self.w = w }
    /// A rotation of `angle` radians around `axis`.
    public init(angle: Float, axis: Vec3) {
        let a = axis.normalized * sinf(angle / 2)
        self.init(x: a.x, y: a.y, z: a.z, w: cosf(angle / 2))
    }
    public static let identity = Quat()
    /// Applies `b` first, then `a`.
    public static func * (a: Quat, b: Quat) -> Quat {
        Quat(x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
             y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
             z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
             w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z)
    }
    public static func * (q: Quat, v: Vec3) -> Vec3 {
        let u = Vec3(q.x, q.y, q.z)
        let t = u.cross(v) * 2
        return v + t * q.w + u.cross(t)
    }
}

public struct Color: Equatable, BitwiseCopyable, Sendable {
    /// Linear, not sRGB.
    public var r: Float, g: Float, b: Float, a: Float
    public init(_ r: Float = 1, _ g: Float = 1, _ b: Float = 1, _ a: Float = 1) { self.r = r; self.g = g; self.b = b; self.a = a }
}

public struct Entity: Hashable, BitwiseCopyable, Sendable {
    public var index: UInt32, generation: UInt32
    public init(index: UInt32 = .max, generation: UInt32 = 0) { self.index = index; self.generation = generation }
    public static let none = Entity()
    init(_ e: DumbEntity) { self.init(index: e.index, generation: e.generation) }
    var raw: DumbEntity { DumbEntity(index: index, generation: generation) }
}

/// An interned string. Make one with `world.str("...")` and read it with `world.string(_:)`.
public struct Str: Hashable, BitwiseCopyable, Sendable { public var id: UInt32 = 0; public init(id: UInt32 = 0) { self.id = id } }
/// An asset path. Make one with `world.asset("...")`.
public struct Asset: Hashable, BitwiseCopyable, Sendable { public var path = Str(); public init(path: Str = Str()) { self.path = path } }

// MARK: - Components

/// A component: a struct of plain fields with default values.
///
/// Allowed field types: Float, Int32, UInt32, Bool, Vec2, Vec3, Quat, Color, Str, Asset, Entity.
/// The inspector, scene files and circuits see the fields automatically.
public protocol Component: BitwiseCopyable {
    init()
    /// Its identity across languages. Defaults to the type's name, with the types it is nested in as
    /// namespaces: `enum Combat { struct Health: Component { ... } }` is called `Combat::Health`.
    static var name: String { get }
}
extension Component {
    public static var name: String {
        // "Module.Outer.Inner"; private types have a part like "(unknown context at ...)".
        String(reflecting: Self.self).split(separator: ".").dropFirst().filter { !$0.hasPrefix("(") }.joined(separator: "::")
    }
}

/// Built-in components, laid out exactly like the engine's.
public struct Transform: Component {
    public var position = Vec3.zero
    public var rotation = Quat.identity
    public var scale = Vec3.one
    public init() {}
    public init(_ x: Float, _ y: Float, _ z: Float) { position = Vec3(x, y, z) }
    public var forward: Vec3 { rotation * .forward }
}
public struct Velocity: Component { public var linear = Vec3.zero, angular = Vec3.zero; public init() {} }
public struct Velocity2D: Component { public var linear = Vec2(), angular: Float = 0; public init() {} }
public struct Parent: Component { public var entity = Entity.none; public init() {} }
public struct Name: Component { public var value = Str(); public init() {} }
public struct SceneInstance: Component { public var scene = Asset(); public init() {} }
public struct MeshRenderer: Component {
    public var mesh = Asset(), texture = Asset(), color = Color()
    public var metallic: Float = 0, roughness: Float = 0.6, emissive: Float = 0
    public var castShadows = true
    public var shader = Asset()
    public init() {}
}

public struct Sprite: Component {
    public var texture = Asset(), color = Color(), size = Vec2(1, 1)
    public var uvMin = Vec2(0, 0), uvMax = Vec2(1, 1)
    public var layer: Int32 = 0
    public init() {}
}
public struct Text: Component {
    public var value = Str(), font = Asset(), size: Float = 0.5, color = Color()
    /// 0 left, 1 center, 2 right.
    public var align: UInt32 = 1
    public var width: Float = 0, layer: Int32 = 0, localized = true
    public init() {}
}
public struct UiBar: Component {
    public var value: Float = 1
    /// 0 surface, 1 control, 2 accent, 3 custom.
    public var fill: UInt32 = 2
    public var color = Color()
    public init() {}
}
public struct UiToggle: Component { public var on = false, enabled = true; public init() {} }
public struct UiSlider: Component {
    public var value: Float = 0.5, min: Float = 0, max: Float = 1, step: Float = 0
    public var enabled = true
    public init() {}
}
/// Exists on every machine of a network game. `owner` simulates it: 0 is the host.
public struct Networked: Component { public var owner: UInt32 = 0; public init() {}; public init(owner: UInt32) { self.owner = owner } }

private func describe<T: Component>(_: T.Type) -> [(String, UInt32, Int)]? {
    var out: [(String, UInt32, Int)] = []
    var at = 0
    func add(_ label: String, _ kind: UInt32, _ size: Int, _ align: Int) {
        at = (at + align - 1) & ~(align - 1)
        out.append((label, kind, at))
        at += size
    }
    for child in Mirror(reflecting: T()).children {
        let n = child.label ?? "?"
        switch child.value {
        case is Float: add(n, 0, 4, 4)
        case is Int32: add(n, 1, 4, 4)
        case is UInt32: add(n, 2, 4, 4)
        case is Bool: add(n, 3, 1, 1)
        case is Vec2: add(n, 4, 8, 4)
        case is Vec3: add(n, 5, 12, 4)
        case is Quat: add(n, 7, 16, 4)
        case is Color: add(n, 8, 16, 4)
        case is Str: add(n, 9, 4, 4)
        case is Asset: add(n, 10, 4, 4)
        case is Entity: add(n, 11, 8, 4)
        default: return nil
        }
    }
    return at == MemoryLayout<T>.size ? out : nil
}

// MARK: - App and World

public enum Stage: UInt32 { case start, preUpdate, fixedUpdate, update, postUpdate }

public struct App {
    let raw: OpaquePointer

    public func register<T: Component>(_ type: T.Type) {
        guard let fields = describe(type) else {
            print("[Error] Swift component \(T.name) has a field of an unsupported type")
            return
        }
        // Field names need stable addresses for the duration of the call.
        let names = fields.map { Array($0.0.utf8) }
        let flat = names.flatMap { $0 }
        flat.withUnsafeBufferPointer { buf in
            var at = 0
            let c = zip(fields, names).map { f, n -> DumbField in
                defer { at += n.count }
                return DumbField(name: DumbStr(ptr: buf.baseAddress.map { $0 + at }, len: n.count), kind: f.1, offset: UInt32(f.2))
            }
            var value = T()
            // The engine wants the size including tail padding, which Swift calls the stride.
            withUnsafeBytes(of: &value) { v in
                var bytes = [UInt8](v)
                bytes += [UInt8](repeating: 0, count: MemoryLayout<T>.stride - bytes.count)
                let id = withStr(T.name) {
                    let size = fields.isEmpty ? 0 : UInt32(MemoryLayout<T>.stride)
                    return api.pointee.register_component(raw, $0, size, UInt32(MemoryLayout<T>.alignment), c, c.count, bytes)
                }
                if id != .max, let model = type as? any Model.Type { setBody(id, model) }
            }
        }
    }

    private func setBody<T: Model>(_ id: UInt32, _: T.Type) {
        let ctx = Unmanaged.passRetained(Body { $1.loadUnaligned(as: T.self).body.emit($0) }).toOpaque()
        api.pointee.set_body(raw, id, { model, component, ctx in
            Unmanaged<Body>.fromOpaque(ctx!).takeUnretainedValue().f(model!, component!)
        }, ctx)
    }

    /// Adds a system that runs once per frame (or per fixed step) in the given stage.
    public func system(_ name: String, _ stage: Stage = .update, _ f: @escaping (World) -> Void) {
        final class Box { let f: (World) -> Void; init(_ f: @escaping (World) -> Void) { self.f = f } }
        let ctx = Unmanaged.passRetained(Box(f)).toOpaque()
        withStr(name) {
            api.pointee.add_system(raw, stage.rawValue, $0, { w, ctx in
                Unmanaged<Box>.fromOpaque(ctx!).takeUnretainedValue().f(World(raw: w!))
            }, ctx)
        }
    }
}

public struct RayHit { public var entity: Entity, point: Vec3, normal: Vec3, fraction: Float }
public struct Hand { public var active: Bool, position: Vec3, rotation: Quat, select: Float, grab: Float, stick: Vec2 }
public enum Push: UInt32 { case force, impulse, torque, angularImpulse }

/// What was logged about components, to say it only once.
nonisolated(unsafe) private var complaints: Set<String> = []

/// All entities. Only valid inside the system it was passed to.
public struct World {
    let raw: OpaquePointer

    /// The engine ignores calls with the id `.max`: a mistake must not take the editor down.
    private func id<T: Component>(_: T.Type) -> UInt32 {
        let i = withStr(T.name) { api.pointee.component_id(raw, $0) }
        let size = i == .max ? 0 : Int(api.pointee.component_size(raw, i))
        if i != .max && (size == MemoryLayout<T>.stride || size == 0 && MemoryLayout<T>.size == 0) { return i }
        if complaints.insert(T.name).inserted {
            let m = "component \(T.name) " + (i == .max ? "is not registered" : "has other fields in the engine")
            withStr(m) { api.pointee.log(raw, 2, $0) }
        }
        return .max
    }

    public var dt: Float { var d: Float = 0, e: Double = 0; api.pointee.time(raw, &d, &e); return d }
    public var elapsed: Double { var d: Float = 0, e: Double = 0; api.pointee.time(raw, &d, &e); return e }

    public func str(_ s: String) -> Str { Str(id: withStr(s) { api.pointee.intern(raw, $0) }) }
    public func asset(_ path: String) -> Asset { Asset(path: str(path)) }
    public func string(_ s: Str) -> String {
        let r = api.pointee.string(raw, s.id)
        return String(decoding: UnsafeBufferPointer(start: r.ptr, count: r.len), as: UTF8.self)
    }
    public func log(_ message: String) { withStr(message) { api.pointee.log(raw, 0, $0) } }

    public func spawn() -> Entity { Entity(api.pointee.spawn(raw)) }
    /// Also despawns children.
    @discardableResult public func despawn(_ e: Entity) -> Bool { api.pointee.despawn(raw, e.raw) }
    public func find(_ name: String) -> Entity? {
        let e = Entity(withStr(name) { api.pointee.find(raw, $0) })
        return e == .none ? nil : e
    }
    @discardableResult public func set<T: Component>(_ e: Entity, _ v: T) -> Bool {
        withUnsafePointer(to: v) { api.pointee.insert(raw, e.raw, id(T.self), $0) }
    }
    @discardableResult public func remove<T: Component>(_ e: Entity, _: T.Type) -> Bool { api.pointee.remove(raw, e.raw, id(T.self)) }
    public func get<T: Component>(_ e: Entity, _: T.Type) -> T? {
        api.pointee.get(raw, e.raw, id(T.self), false)?.assumingMemoryBound(to: T.self).pointee
    }
    /// Edits a component in place. Returns nil if the entity does not have it.
    @discardableResult public func update<T: Component, R>(_ e: Entity, _: T.Type, _ f: (inout T) -> R) -> R? {
        guard let p = api.pointee.get(raw, e.raw, id(T.self), true) else { return nil }
        return f(&p.assumingMemoryBound(to: T.self).pointee)
    }

    /// Gives a model with bones an entity for each, to move it with. Those that are there already stay.
    public func addJoints(_ model: Entity) { api.pointee.add_joints(raw, model.raw) }
    /// The entity that moves this bone of a model.
    public func joint(_ model: Entity, _ bone: String) -> Entity? {
        let e = Entity(withStr(bone) { api.pointee.joint(raw, model.raw, $0) })
        return e == .none ? nil : e
    }

    /// Places a scene. Its contents become children of the returned entity.
    @discardableResult public func instantiate(_ scene: String, at p: Vec3 = .zero) -> Entity {
        Entity(withStr(scene) { api.pointee.instantiate(raw, $0, [p.x, p.y, p.z]) })
    }
    /// Leaves this scene for another one, at the start of the next frame.
    public func changeScene(_ scene: String) { withStr(scene) { api.pointee.change_scene(raw, $0) } }

    /// The text for `key` in the player's language.
    public func translate(_ key: String) -> String { string(Str(id: withStr(key) { api.pointee.translate(raw, $0) })) }
    public func setLanguage(_ code: String) { withStr(code) { api.pointee.set_language(raw, $0) } }

    public var net: Net { Net(raw: raw) }

    /// `name` is a key such as "Space" or "W".
    public func key(_ name: String) -> Bool { withStr(name) { api.pointee.key(raw, $0, false) } }
    public func keyPressed(_ name: String) -> Bool { withStr(name) { api.pointee.key(raw, $0, true) } }
    /// Whether the player clicked this button or toggle in this frame, or confirmed this text field with Enter.
    public func clicked(_ e: Entity) -> Bool { api.pointee.ui(raw, e.raw, 0) }
    /// Whether the player changed this toggle, slider or text field in this frame.
    public func changed(_ e: Entity) -> Bool { api.pointee.ui(raw, e.raw, 1) }
    /// Whether the pointer is on the user interface, so that a click is not meant for the game.
    public var isOverUI: Bool { api.pointee.ui(raw, Entity.none.raw, 5) }
    /// WASD, arrow keys and the left XR stick.
    public var movement: Vec2 { var v = [Float](repeating: 0, count: 2); api.pointee.movement(raw, &v); return Vec2(v[0], v[1]) }
    public func hand(right: Bool) -> Hand {
        let h = api.pointee.hand(raw, right ? 1 : 0)
        return Hand(active: h.active, position: Vec3(h.position.0, h.position.1, h.position.2),
                    rotation: Quat(x: h.rotation.0, y: h.rotation.1, z: h.rotation.2, w: h.rotation.3),
                    select: h.select, grab: h.grab, stick: Vec2(h.stick.0, h.stick.1))
    }

    public func push(_ e: Entity, _ kind: Push, _ v: Vec3) { api.pointee.push(raw, e.raw, kind.rawValue, [v.x, v.y, v.z]) }
    /// Closest hit from `origin` along `ray`, whose length is the reach.
    public func raycast(from o: Vec3, along r: Vec3) -> RayHit? {
        var out = [Float](repeating: 0, count: 7)
        let e = Entity(api.pointee.raycast(raw, [o.x, o.y, o.z], [r.x, r.y, r.z], &out))
        return e == .none ? nil : RayHit(entity: e, point: Vec3(out[0], out[1], out[2]), normal: Vec3(out[3], out[4], out[5]), fraction: out[6])
    }

    private func chunks(_ ids: [UInt32], _ write: [Bool], _ f: (Int, UnsafePointer<DumbEntity>, UnsafePointer<UnsafeMutableRawPointer?>) -> Void) {
        withoutActuallyEscaping(f) { f in
            var f = f
            withUnsafeMutablePointer(to: &f) { p in
                api.pointee.for_each_chunk(raw, ids, write, ids.count, { ctx, n, es, cols in
                    typealias F = (Int, UnsafePointer<DumbEntity>, UnsafePointer<UnsafeMutableRawPointer?>) -> Void
                    ctx!.assumingMemoryBound(to: F.self).pointee(n, es!, cols!)
                }, p)
            }
        }
    }

    /// Runs `f` for every entity with an `A`. Do not spawn, despawn or add components inside.
    public func each<A: Component>(_: A.Type, _ f: (Entity, inout A) -> Void) {
        chunks([id(A.self)], [true]) { n, es, c in
            let a = c[0]!.assumingMemoryBound(to: A.self)
            for i in 0..<n { f(Entity(es[i]), &a[i]) }
        }
    }
    /// Edits `A` while reading `B`.
    public func each<A: Component, B: Component>(_: A.Type, reading _: B.Type, _ f: (Entity, inout A, B) -> Void) {
        chunks([id(A.self), id(B.self)], [true, false]) { n, es, c in
            let a = c[0]!.assumingMemoryBound(to: A.self), b = c[1]!.assumingMemoryBound(to: B.self)
            for i in 0..<n { f(Entity(es[i]), &a[i], b[i]) }
        }
    }
    /// Edits both `A` and `B`.
    public func each<A: Component, B: Component>(_: A.Type, _: B.Type, _ f: (Entity, inout A, inout B) -> Void) {
        chunks([id(A.self), id(B.self)], [true, true]) { n, es, c in
            let a = c[0]!.assumingMemoryBound(to: A.self), b = c[1]!.assumingMemoryBound(to: B.self)
            for i in 0..<n { f(Entity(es[i]), &a[i], &b[i]) }
        }
    }
    /// Entities having an `A`, for when you want to change the world while looping.
    public func entities<A: Component>(with _: A.Type) -> [Entity] {
        var out: [Entity] = []
        chunks([id(A.self)], [false]) { n, es, _ in for i in 0..<n { out.append(Entity(es[i])) } }
        return out
    }
}

// MARK: - Models in code

private final class Body {
    let f: (OpaquePointer, UnsafeRawPointer) -> Void
    init(_ f: @escaping (OpaquePointer, UnsafeRawPointer) -> Void) { self.f = f }
}

/// A shape, or several with modifiers around them.
public struct Solid: Part {
    fileprivate let emit: (OpaquePointer) -> Void
    public var solid: Solid { self }

    fileprivate init(_ emit: @escaping (OpaquePointer) -> Void) { self.emit = emit }
    /// Puts `parts` on the stack, and then what is made of them.
    fileprivate init(_ what: DumbSolid, _ numbers: [Float] = [], ints: [UInt32] = [], text: String = "", of parts: [Solid] = []) {
        self.init { m in
            for p in parts { p.emit(m) }
            withStr(text) { api.pointee.add_solid(m, UInt32(what.rawValue), numbers, numbers.count, ints, ints.count, $0) }
        }
    }
    fileprivate static func group(_ parts: [Solid]) -> Solid {
        parts.count == 1 ? parts[0] : Solid(DUMB_GROUP, ints: [UInt32(parts.count)], of: parts)
    }
}

/// Whatever can be a part of a model: a `Solid`, or a component that has a `body`.
public protocol Part { var solid: Solid { get } }

/// A component that describes a mesh. The mesh follows its fields.
public protocol Model: Component, Part {
    @ModelBuilder var body: Solid { get }
}
extension Model { public var solid: Solid { body } }

@resultBuilder
public enum ModelBuilder {
    public static func buildExpression(_ p: some Part) -> [Solid] { [p.solid] }
    /// Lets statements such as `x += 1` stand between the parts.
    public static func buildExpression(_: Void) -> [Solid] { [] }
    public static func buildBlock(_ p: [Solid]...) -> [Solid] { p.flatMap { $0 } }
    public static func buildOptional(_ p: [Solid]?) -> [Solid] { p ?? [] }
    public static func buildEither(first p: [Solid]) -> [Solid] { p }
    public static func buildEither(second p: [Solid]) -> [Solid] { p }
    public static func buildArray(_ p: [[Solid]]) -> [Solid] { p.flatMap { $0 } }
    public static func buildLimitedAvailability(_ p: [Solid]) -> [Solid] { p }
    public static func buildFinalResult(_ p: [Solid]) -> [Solid] { p }
    public static func buildFinalResult(_ p: [Solid]) -> Solid { .group(p) }
}

/// A box around the origin.
public func Cuboid(_ x: Float, _ y: Float, _ z: Float, radius: Float = 0) -> Solid { Solid(DUMB_CUBOID, [x, y, z, radius]) }
public func Sphere(_ radius: Float) -> Solid { Solid(DUMB_SPHERE, [radius]) }
public func Cylinder(_ radius: Float, _ height: Float) -> Solid { Cone(radius, radius, height) }
/// The radius at the bottom, and at the top.
public func Cone(_ bottom: Float, _ top: Float, _ height: Float) -> Solid {
    let h = height / 2
    return Lathe([Vec2(0, -h), Vec2(bottom, -h), Vec2(top, h), Vec2(0, h)])
}
/// The height includes the round ends.
public func Capsule(_ radius: Float, _ height: Float) -> Solid { Solid(DUMB_CAPSULE, [radius, height]) }
/// A ring lying flat: its radius, and that of the tube.
public func Torus(_ radius: Float, _ tube: Float) -> Solid { Solid(DUMB_TORUS, [radius, tube]) }
/// A flat rectangle that faces up.
public func Plane(_ x: Float, _ z: Float) -> Solid { Solid(DUMB_PLANE, [x, z]) }
/// Turns a line around the Y axis. Its points are (distance from the axis, height).
public func Lathe(_ points: [Vec2]) -> Solid { Solid(DUMB_LATHE, points.flatMap { [$0.x, $0.y] }) }
/// Gives a flat outline some depth along Z.
public func Extrude(_ outline: [Vec2], _ depth: Float) -> Solid { Solid(DUMB_EXTRUDE, [depth] + outline.flatMap { [$0.x, $0.y] }) }
/// A pipe along points, with its radius at the start and at the end.
public func Tube(_ path: [Vec3], _ start: Float, _ end: Float) -> Solid { Solid(DUMB_TUBE, [start, end] + path.flatMap { [$0.x, $0.y, $0.z] }) }
/// A sheet of `columns` times `rows` squares. `f` gets two numbers from 0 to 1 and returns a point.
public func Surface(_ columns: Int, _ rows: Int, _ f: (Float, Float) -> Vec3) -> Solid {
    // More than the renderer accepts; this only keeps a mistake from filling the memory.
    let columns = min(max(columns, 1), 4096), rows = min(max(rows, 1), 4096)
    var v: [Float] = []
    v.reserveCapacity((columns + 1) * (rows + 1) * 3)
    for r in 0...rows {
        for c in 0...columns {
            let p = f(Float(c) / Float(columns), Float(r) / Float(rows))
            v.append(p.x); v.append(p.y); v.append(p.z)
        }
    }
    return Solid(DUMB_SURFACE, v, ints: [UInt32(columns)])
}
/// Your own triangles: three indices each, counterclockwise when seen from outside.
public func Triangles(_ points: [Vec3], _ indices: [UInt32]) -> Solid { Solid(DUMB_TRIANGLES, points.flatMap { [$0.x, $0.y, $0.z] }, ints: indices) }

public func Group(@ModelBuilder _ parts: () -> Solid) -> Solid { parts() }
/// Parts that move with a joint, which is at the origin of this. Move the whole to where the joint should be.
public func Bone(_ name: String, @ModelBuilder _ parts: () -> Solid) -> Solid { Solid(DUMB_BONE, text: name, of: [parts()]) }
private func stack(_ d: Vec3, _ spacing: Float, _ parts: [Solid]) -> Solid {
    Solid(DUMB_STACK, [d.x, d.y, d.z, spacing], ints: [UInt32(parts.count)], of: parts)
}
/// From left to right, with this much space between them. The whole is centred on the origin.
public func HStack(_ spacing: Float = 0, @ModelBuilder _ parts: () -> [Solid]) -> Solid { stack(.right, spacing, parts()) }
/// From top to bottom.
public func VStack(_ spacing: Float = 0, @ModelBuilder _ parts: () -> [Solid]) -> Solid { stack(-.up, spacing, parts()) }
/// From back to front.
public func ZStack(_ spacing: Float = 0, @ModelBuilder _ parts: () -> [Solid]) -> Solid { stack(-.forward, spacing, parts()) }

/// They work from the inside out: what is written first happens first.
extension Part {
    public func offset(_ x: Float, _ y: Float, _ z: Float) -> Solid { Solid(DUMB_OFFSET, [x, y, z], of: [solid]) }
    /// Turns around the origin, as all rotations here do.
    public func rotate(_ q: Quat) -> Solid { Solid(DUMB_ROTATE, [q.x, q.y, q.z, q.w], of: [solid]) }
    /// In radians.
    public func rotateX(_ angle: Float) -> Solid { rotate(Quat(angle: angle, axis: .right)) }
    public func rotateY(_ angle: Float) -> Solid { rotate(Quat(angle: angle, axis: .up)) }
    public func rotateZ(_ angle: Float) -> Solid { rotate(Quat(angle: angle, axis: -.forward)) }
    public func scale(_ by: Float) -> Solid { stretch(by, by, by) }
    /// Scales each axis by itself. Negative numbers mirror.
    public func stretch(_ x: Float, _ y: Float, _ z: Float) -> Solid { Solid(DUMB_STRETCH, [x, y, z], of: [solid]) }
    /// Moves it so that this point of its bounding box, from -1 to 1 on each axis, is at the origin.
    public func anchor(_ x: Float, _ y: Float, _ z: Float) -> Solid { Solid(DUMB_ANCHOR, [x, y, z], of: [solid]) }
    /// For parts that have no colour of their own.
    public func color(_ c: Color) -> Solid { Solid(DUMB_TINT, [c.r, c.g, c.b, c.a], of: [solid]) }
    /// How many sides round things get.
    public func segments(_ n: Int) -> Solid { Solid(DUMB_SEGMENTS, ints: [UInt32(clamping: n)], of: [solid]) }
    /// Shows the triangles instead of smoothing them.
    public func flat() -> Solid { Solid(DUMB_FLAT, of: [solid]) }
    /// A picture from the project, for parts that have none of their own.
    public func texture(_ path: String) -> Solid { Solid(DUMB_TEXTURE, text: path, of: [solid]) }
    /// Lays the picture flat onto every side, and repeats it after this many metres.
    public func tile(_ metres: Float) -> Solid { Solid(DUMB_TILE, [metres], of: [solid]) }
    /// Shows a part of the picture, with numbers from 0 to 1.
    public func uv(_ left: Float, _ top: Float, _ width: Float, _ height: Float) -> Solid { Solid(DUMB_UV, [left, top, width, height], of: [solid]) }
    /// Lets it follow the bones that go through it, and bend within this distance of their joints.
    public func skin(_ softness: Float) -> Solid { Solid(DUMB_SKIN, [softness], of: [solid]) }
    /// Cuts something out. Both have to be closed.
    public func subtracting(@ModelBuilder _ parts: () -> Solid) -> Solid { Solid(DUMB_SUBTRACT, of: [solid, parts()]) }
    /// Leaves what is in both.
    public func intersecting(@ModelBuilder _ parts: () -> Solid) -> Solid { Solid(DUMB_INTERSECT, of: [solid, parts()]) }
}

/// Soft random hills and valleys, from -1 to 1, about one unit apart.
public func noise(_ p: Vec3) -> Float { api.pointee.noise([p.x, p.y, p.z]) }

/// Numbers that look random, and are the same ones for the same seed on every machine.
public struct Random {
    private var state: UInt64
    private static func mix(_ x: UInt64) -> UInt64 {
        var x = x
        x = (x ^ x >> 30) &* 0xbf58476d1ce4e5b9
        x = (x ^ x >> 27) &* 0x94d049bb133111eb
        return x ^ x >> 31
    }
    public init(_ seed: Int32) { state = Self.mix(UInt64(bitPattern: Int64(seed))) }
    /// From `min` up to `max`.
    public mutating func range(_ min: Float, _ max: Float) -> Float {
        state = state &+ 0x9e3779b97f4a7c15
        return min + (max - min) * (Float(Self.mix(state) >> 40) / Float(1 << 24))
    }
}

// MARK: - Network

public enum NetStatus: UInt32 { case offline, connecting, host, client }
public struct Message { public var from: UInt32, name: String, data: [UInt8] }

/// The network game this machine is in, if any. See `World.net`.
public struct Net {
    let raw: OpaquePointer
    private var state: DumbNet { api.pointee.net_state(raw) }
    private func text(_ s: DumbStr) -> String { String(decoding: UnsafeBufferPointer(start: s.ptr, count: s.len), as: UTF8.self) }
    private func list(_ l: UInt32, _ n: UInt32) -> [UInt32] { (0..<n).map { api.pointee.net_peer(raw, l, $0) } }

    public var status: NetStatus { NetStatus(rawValue: state.status) ?? .offline }
    /// Whether this machine decides what happens. True without a network game too.
    public var isHost: Bool { status == .offline || status == .host }
    public var me: UInt32 { state.me }
    public var peers: [UInt32] { list(0, state.peers) }
    /// Since the last frame.
    public var joined: [UInt32] { list(1, state.joined) }
    public var left: [UInt32] { list(2, state.left) }
    /// What others need to join, once hosting has begun.
    public var ticket: String { text(state.ticket) }
    public var error: String { text(state.error) }

    public func host(port: UInt16 = 7777, maxPlayers: UInt32 = 16) { api.pointee.net_host(raw, port, maxPlayers) }
    public func join(_ ticket: String) { withStr(ticket) { api.pointee.net_join(raw, $0) } }
    public func leave() { api.pointee.net_leave(raw) }
    /// Makes an entity networked and gives it to a player, along with what is below it. For hosts.
    public func setOwner(of e: Entity, to peer: UInt32) { api.pointee.net_own(raw, e.raw, peer) }
    /// Without `to`, everybody else gets it. 0 is the host.
    public func send(_ name: String, _ data: [UInt8] = [], to: UInt32? = nil) {
        withStr(name) { api.pointee.net_send(raw, to.map(Int32.init) ?? -1, $0, data, data.count) }
    }
    /// What arrived since the last frame. Other players' machines can send anything: check the data.
    public var messages: [Message] {
        (0..<state.messages).map {
            let m = api.pointee.net_message(raw, $0)
            return Message(from: m.from, name: text(m.name), data: Array(UnsafeBufferPointer(start: m.data, count: m.len)))
        }
    }
}
