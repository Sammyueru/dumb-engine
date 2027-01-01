const MAX_LIGHTS = 16u;

struct PointLight { pos_range: vec4f, color: vec4f }
struct View {
    clip: mat4x4f,
    shadow: mat4x4f,
    eye: vec4f,
    sun_dir: vec4f,    // w: 1 if shadows are on
    sun_color: vec4f,
    sky: vec4f,        // w: seconds since the start
    count: vec4u,      // point lights, width and height of the target
    lights: array<PointLight, MAX_LIGHTS>,
}
@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
// Arrays are textures, since WebGL has no storage buffers: texel i of one that is w wide (see table.rs).
fn cell(i: u32, w: u32) -> vec2u { return vec2u(i % w, i / w); }
// For each model that is posed: three rows for the model itself, which stays, and then for each of its bones.
@group(0) @binding(3) var poses: texture_2d<f32>;
fn pose(i: u32) -> vec4f { return textureLoad(poses, cell(i, textureDimensions(poses).x), 0); }
// For each vertex of a mesh with bones: four times the bone in the low half, and how much it counts in the high one.
@group(2) @binding(0) var skin: texture_2d<u32>;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Instance {
    @location(4) r0: vec4f, @location(5) r1: vec4f, @location(6) r2: vec4f,
    @location(7) color: vec4f,
    @location(8) params: vec4f,
}
// The instance as a vertex sees it that follows bones. params.w is 0 if there is no pose, or else 1 + where it begins
// in poses.
fn posed(i: Instance, vertex: u32) -> Instance {
    if (i.params.w == 0.0) { return i; }
    let first = (u32(i.params.w) - 1u) * 3u;
    var a = vec4f(); var b = vec4f(); var c = vec4f();
    let bones = textureLoad(skin, cell(vertex, textureDimensions(skin).x), 0);
    for (var k = 0u; k < 4u; k++) {
        let s = bones[k];
        let p = first + (s & 0xffffu) * 3u;
        let weight = f32(s >> 16u) / 65535.0;
        a += pose(p) * weight; b += pose(p + 1u) * weight; c += pose(p + 2u) * weight;
    }
    var o = i;
    o.r0 = i.r0.x * a + i.r0.y * b + i.r0.z * c + vec4f(0.0, 0.0, 0.0, i.r0.w);
    o.r1 = i.r1.x * a + i.r1.y * b + i.r1.z * c + vec4f(0.0, 0.0, 0.0, i.r1.w);
    o.r2 = i.r2.x * a + i.r2.y * b + i.r2.z * c + vec4f(0.0, 0.0, 0.0, i.r2.w);
    return o;
}
fn world_pos(i: Instance, p: vec3f) -> vec3f {
    let v = vec4f(p, 1.0);
    return vec3f(dot(i.r0, v), dot(i.r1, v), dot(i.r2, v));
}

struct MeshOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
    @location(4) @interpolate(flat) params: vec4f,
    //+ @location(5) local: vec3f,
}

// Lines with //+ are only in shaders made from circuits. Those bring the functions custom_look and
// custom_offset, and the constants DISPLACES and TRANSPARENT.

// What a circuit can know about a point of the surface.
struct Surf {
    position: vec3f, local: vec3f,
    normal: vec3f, view: vec3f,
    uv: vec2f,
    color: vec4f,      // of the MeshRenderer, with its texture for pixels
    params: vec4f,
}
// And what it decides.
struct Look { color: vec4f, metallic: f32, roughness: f32, emissive: vec3f }

// Cofactor matrix: right for non-uniform and mirrored scale, without an inverse.
fn world_normal(i: Instance, n: vec3f) -> vec3f {
    let c0 = cross(i.r1.xyz, i.r2.xyz); let c1 = cross(i.r2.xyz, i.r0.xyz); let c2 = cross(i.r0.xyz, i.r1.xyz);
    return vec3f(dot(c0, n), dot(c1, n), dot(c2, n));
}

//+ fn offset_pos(i: Instance, p: vec3f, normal: vec3f, uv: vec2f) -> vec3f {
//+     let world = world_pos(i, p);
//+     return world + custom_offset(Surf(world, p, normal, normalize(view.eye.xyz - world), uv, i.color, i.params));
//+ }
//+ // The normal of the moved surface, from two points close by.
//+ fn offset_normal(i: Instance, p: vec3f, n: vec3f, normal: vec3f, uv: vec2f, at: vec3f) -> vec3f {
//+     let size = max(length(vec3f(i.r0.x, i.r1.x, i.r2.x)), max(length(vec3f(i.r0.y, i.r1.y, i.r2.y)), length(vec3f(i.r0.z, i.r1.z, i.r2.z))));
//+     let e = 0.02 / max(size, 1e-6);
//+     let t = normalize(cross(n, select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(n.x) > 0.9)));
//+     let b = cross(n, t);
//+     return cross(offset_pos(i, p + t * e, normal, uv) - at, offset_pos(i, p + b * e, normal, uv) - at);
//+ }

@vertex fn mesh_vs(@builtin(vertex_index) vertex: u32, @location(0) pos: vec3f, @location(1) normal: vec4f, @location(2) uv: vec2f, @location(3) color: vec4f, instance: Instance) -> MeshOut {
    let i = posed(instance, vertex);
    var o: MeshOut;
    o.world = world_pos(i, pos);
    o.clip = view.clip * vec4f(o.world, 1.0);
    o.normal = world_normal(i, normal.xyz);
    //+ o.local = pos;
    //+ if (DISPLACES) {
    //+     let n = normalize(o.normal);
    //+     o.world = offset_pos(i, pos, n, uv);
    //+     o.clip = view.clip * vec4f(o.world, 1.0);
    //+     o.normal = offset_normal(i, pos, normalize(normal.xyz), n, uv, o.world);
    //+ }
    o.uv = uv;
    o.color = color * i.color;
    o.params = i.params;
    return o;
}
@vertex fn shadow_vs(@builtin(vertex_index) vertex: u32, @location(0) pos: vec3f, i: Instance) -> @builtin(position) vec4f {
    return view.shadow * vec4f(world_pos(posed(i, vertex), pos), 1.0);
}
//+ @vertex fn shadow_offset_vs(@builtin(vertex_index) vertex: u32, @location(0) pos: vec3f, @location(1) normal: vec4f, @location(2) uv: vec2f, instance: Instance) -> @builtin(position) vec4f {
//+     let i = posed(instance, vertex);
//+     return view.shadow * vec4f(offset_pos(i, pos, normalize(world_normal(i, normal.xyz)), uv), 1.0);
//+ }

fn brdf(n: vec3f, v: vec3f, l: vec3f, albedo: vec3f, f0: vec3f, metal: f32, rough: f32) -> vec3f {
    let h = normalize(v + l);
    let nl = max(dot(n, l), 0.0); let nv = max(dot(n, v), 1e-4);
    let nh = max(dot(n, h), 0.0); let vh = max(dot(v, h), 0.0);
    let a = rough * rough; let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let D = a2 / (3.14159265 * d * d);
    let vis = 0.5 / mix(2.0 * nl * nv, nl + nv, a);
    let F = f0 + (1.0 - f0) * pow(1.0 - vh, 5.0);
    return ((1.0 - F) * (1.0 - metal) * albedo / 3.14159265 + D * vis * F) * nl;
}

fn shadow_at(p: vec3f, n: vec3f) -> f32 {
    if (view.sun_dir.w == 0.0) { return 1.0; }
    let c = view.shadow * vec4f(p + n * 0.03, 1.0);
    let uv = c.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) || c.z > 1.0) { return 1.0; }
    let t = 1.0 / vec2f(textureDimensions(shadow_map));
    var s = 0.0;
    for (var x = -0.5; x < 1.0; x += 1.0) {
        for (var y = -0.5; y < 1.0; y += 1.0) {
            s += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(x, y) * t * 1.5, c.z - 0.0005);
        }
    }
    // Fade out towards the edge of the map.
    let e = max(abs(c.x), abs(c.y));
    return mix(s * 0.25, 1.0, smoothstep(0.85, 1.0, e));
}

fn tonemap(x: vec3f) -> vec3f {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
}

fn shade(i: MeshOut, front: bool) -> vec4f {
    let tinted = textureSample(tex, samp, i.uv) * i.color;
    let n = normalize(i.normal) * select(-1.0, 1.0, front);
    let v = normalize(view.eye.xyz - i.world);
    var look = Look(tinted, i.params.x, i.params.y, tinted.rgb * i.params.z);
    //+ look = custom_look(Surf(i.world, i.local, n, v, i.uv, tinted, i.params));
    let base = look.color;
    let metal = clamp(look.metallic, 0.0, 1.0); let rough = clamp(look.roughness, 0.05, 1.0);
    let f0 = mix(vec3f(0.04), base.rgb, metal);
    var c = brdf(n, v, view.sun_dir.xyz, base.rgb, f0, metal, rough) * view.sun_color.rgb * shadow_at(i.world, n);
    for (var k = 0u; k < view.count.x; k++) {
        let L = view.lights[k];
        let d = L.pos_range.xyz - i.world;
        let r = length(d);
        let w = clamp(1.0 - pow(r / L.pos_range.w, 4.0), 0.0, 1.0);
        c += brdf(n, v, d / max(r, 1e-4), base.rgb, f0, metal, rough) * L.color.rgb * w * w / (r * r + 0.01);
    }
    // Hemisphere ambient and a rough sky reflection stand in for image based lighting.
    let hemi = mix(vec3f(0.35, 0.33, 0.31), vec3f(1.0), n.y * 0.5 + 0.5) * view.sky.rgb;
    let fres = f0 + (max(vec3f(1.0 - rough), f0) - f0) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    c += hemi * (base.rgb * (1.0 - metal) + fres);
    c += look.emissive;
    return vec4f(tonemap(c), base.a);
}
@fragment fn mesh_fs(i: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4f { return shade(i, front); }
// Transparent texels of opaque things must not let the room through.
@fragment fn mesh_opaque_fs(i: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4f { return vec4f(shade(i, front).rgb, 1.0); }

struct SpriteOut { @builtin(position) clip: vec4f, @location(0) uv: vec2f, @location(1) color: vec4f }
@vertex fn sprite_vs(@builtin(vertex_index) k: u32, i: Instance) -> SpriteOut {
    let q = vec2f(f32(k & 1u), f32(k >> 1u));
    var o: SpriteOut;
    o.clip = view.clip * vec4f(world_pos(i, vec3f(q - 0.5, 0.0)), 1.0);
    o.uv = mix(i.params.xy, i.params.zw, vec2f(q.x, 1.0 - q.y));
    o.color = i.color;
    return o;
}
@fragment fn sprite_fs(i: SpriteOut) -> @location(0) vec4f {
    let c = textureSample(tex, samp, i.uv) * i.color;
    if (c.a < 0.004) { discard; }
    return c;
}

// egui's colours are multiplied by alpha in sRGB, and blending here does it once more in linear light.
// Four samples per pixel keep small text sharp: panels have more pixels than the screen shows of them,
// and neither one sample nor a mip map would make use of those.
@fragment fn panel_fs(i: SpriteOut) -> @location(0) vec4f {
    let x = dpdx(i.uv); let y = dpdy(i.uv);
    let a = x * 0.125 + y * 0.375; let b = x * 0.375 - y * 0.125;
    let c = (textureSampleLevel(tex, samp, i.uv + a, 0.0) + textureSampleLevel(tex, samp, i.uv - a, 0.0)
        + textureSampleLevel(tex, samp, i.uv + b, 0.0) + textureSampleLevel(tex, samp, i.uv - b, 0.0)) * 0.25;
    if (c.a < 0.004) { discard; }
    return vec4f(min(c.rgb / pow(c.a, 2.2), vec3f(1.0)), c.a);
}

// ---- vector images (see vector.rs) ----

struct Path {
    bounds: vec4f,
    paint: vec4f, paint2: vec4f,
    size: vec2f, bands: u32, flags: u32,
    stops: u32, stop_count: u32,
    offset: vec2f,
}
// Five texels for each path, in the order of GpuPath in vector.rs.
@group(1) @binding(0) var paths: texture_2d<u32>;
@group(1) @binding(1) var shapes: texture_2d<u32>;
fn path_at(i: u32) -> Path {
    let w = textureDimensions(paths).x;
    let a = textureLoad(paths, cell(i * 5u, w), 0); let b = textureLoad(paths, cell(i * 5u + 1u, w), 0);
    let c = textureLoad(paths, cell(i * 5u + 2u, w), 0); let d = textureLoad(paths, cell(i * 5u + 3u, w), 0);
    let e = textureLoad(paths, cell(i * 5u + 4u, w), 0);
    return Path(bitcast<vec4f>(a), bitcast<vec4f>(b), bitcast<vec4f>(c), bitcast<vec2f>(d.xy), d.z, d.w, e.x, e.y, bitcast<vec2f>(e.zw));
}
fn shape(i: u32) -> u32 { return textureLoad(shapes, cell(i, textureDimensions(shapes).x), 0).x; }

struct VectorOut {
    @builtin(position) clip: vec4f,
    @location(0) p: vec2f,
    @location(1) color: vec4f,
    @location(2) @interpolate(flat) path: u32,
    @location(3) @interpolate(flat) region: vec4f,
}
// Six vertices per path: a rectangle around it, so a whole image is one draw.
@vertex fn vector_vs(@builtin(vertex_index) v: u32, i: Instance) -> VectorOut {
    let path = path_at(v / 6u);
    let k = array(0u, 1u, 2u, 2u, 1u, 3u)[v % 6u];
    let corner = vec2f(f32(k & 1u), f32(k >> 1u));
    let a = i.params.xy * path.size; let b = i.params.zw * path.size;
    var o: VectorOut;
    o.region = vec4f(min(a, b), max(a, b));
    o.path = v / 6u;
    o.color = i.color;
    let lo = max(path.bounds.xy, o.region.xy); let hi = min(path.bounds.zw, o.region.zw);
    if (any(lo > hi) || path.flags == 0u) { return o; } // outside of this frame of a sprite sheet
    // One pixel more on all sides, for soft edges.
    let to_local = vec2f(1.0, -1.0) / (b - a);
    let mid = world_pos(i, vec3f(((lo + hi) * 0.5 - a) * to_local + vec2f(-0.5, 0.5), 0.0));
    let w = max((view.clip * vec4f(mid, 1.0)).w, 0.0);
    let up = length(vec3f(view.clip[0].y, view.clip[1].y, view.clip[2].y));
    let axis = vec2f(length(vec3f(i.r0.x, i.r1.x, i.r2.x)), length(vec3f(i.r0.y, i.r1.y, i.r2.y))) * abs(to_local);
    let pad = min(3.0 * w / (up * f32(view.count.z)) / max(axis, vec2f(1e-9)), path.size);
    o.p = mix(lo - pad, hi + pad, corner);
    o.clip = view.clip * vec4f(world_pos(i, vec3f((o.p - a) * to_local + vec2f(-0.5, 0.5), 0.0)), 1.0);
    return o;
}

fn point(i: u32) -> vec2f { return vec2f(bitcast<f32>(shape(i)), bitcast<f32>(shape(i + 1u))); }

// How often the outline winds around the pixel, counted along +x (or +y with `swap`), with the pixel
// the curve passes through counted partly. Also how close the closest crossing is, from 0 to 1.
fn winding(p: vec2f, px: vec2f, table: u32, swap: bool) -> vec2f {
    let first = shape(table);
    let last = first + shape(table + 1u);
    var sum = 0.0;
    var near = 0.0;
    for (var k = first; k < last; k++) {
        let q0 = shape(k);
        var a = (point(q0) - p) / px; var b = (point(q0 + 2u) - p) / px; var c = (point(q0 + 4u) - p) / px;
        if (swap) { a = a.yx; b = b.yx; c = c.yx; }
        if (max(a.x, c.x) < -0.5) { break; }
        if ((a.y > 0.0) == (c.y > 0.0)) { continue; }
        // The curve only goes up or only down, so there is exactly one crossing, and which root of the
        // equation it is depends on the direction alone.
        let q = a.y - 2.0 * b.y + c.y;
        let h = a.y - b.y;
        let root = sqrt(max(h * h - q * a.y, 0.0));
        let dir = select(-1.0, 1.0, a.y > 0.0);
        let d = h + dir * root;
        let t = clamp(select(a.y / d, 0.0, abs(d) < 1e-12), 0.0, 1.0);
        let x = mix(mix(a.x, b.x, t), mix(b.x, c.x, t), t);
        sum += dir * clamp(x + 0.5, 0.0, 1.0);
        near = max(near, clamp(1.0 - abs(x) * 2.0, 0.0, 1.0));
    }
    return vec2f(sum, near);
}

fn filled(w: f32, even_odd: bool) -> f32 {
    let a = abs(w);
    if (even_odd) { return 1.0 - abs(1.0 - (a - 2.0 * floor(a * 0.5))); }
    return min(a, 1.0);
}

@fragment fn vector_fs(i: VectorOut) -> @location(0) vec4f {
    let px = max(fwidth(i.p), vec2f(1e-9));
    let path = path_at(i.path);
    // Cells of a sheet end sharply. At the image's own border the soft edge of what touches it may stay.
    let lo = i.region.xy - select(vec2f(0.0), px, i.region.xy <= vec2f(0.0));
    let hi = i.region.zw + select(vec2f(0.0), px, i.region.zw >= path.size);
    if (any(i.p < lo) || any(i.p > hi)) { discard; }
    let n = path.flags & 0xffu;
    let b = vec2u(clamp((i.p - path.bounds.xy) / max(path.bounds.zw - path.bounds.xy, vec2f(1e-9)) * f32(n), vec2f(0.0), vec2f(f32(n - 1u))));
    let at = i.p - path.offset;
    let x = winding(at, px, path.bands + b.y * 2u, false);
    let y = winding(at, px, path.bands + (n + b.x) * 2u, true);
    let odd = (path.flags & 0x10000u) != 0u;
    let fx = filled(x.x, odd); let fy = filled(y.x, odd);
    // Trust the direction that crosses the edge closer to the pixel.
    let cover = clamp(max((fx * x.y + fy * y.y) / max(x.y + y.y, 1e-4), min(fx, fy)), 0.0, 1.0);
    if (cover < 0.002) { discard; }
    var c = path.paint;
    let kind = path.flags >> 17u;
    if (kind != 0u) {
        let u = vec2f(dot(path.paint.xyz, vec3f(i.p, 1.0)), dot(path.paint2.xyz, vec3f(i.p, 1.0)));
        c = gradient(path, select(u.x, length(u), kind == 2u));
    }
    return c * i.color * vec4f(1.0, 1.0, 1.0, cover);
}

fn gradient(path: Path, t: f32) -> vec4f {
    var pos = 0.0;
    var c = vec4f(0.0);
    for (var k = 0u; k < path.stop_count; k++) {
        let s = path.stops + k * 5u;
        let next = bitcast<f32>(shape(s));
        let n = vec4f(point(s + 1u), point(s + 3u));
        if (t < next && k > 0u) {
            c = mix(c, n, (t - pos) / max(next - pos, 1e-6));
            break;
        }
        pos = next;
        c = n;
        if (t < next) { break; }
    }
    // SVG blends gradients as sRGB.
    let lin = select(pow((c.rgb + 0.055) / 1.055, vec3f(2.4)), c.rgb / 12.92, c.rgb <= vec3f(0.04045));
    return vec4f(lin, c.a);
}

struct LineOut { @builtin(position) clip: vec4f, @location(0) color: vec4f }
@vertex fn line_vs(@location(0) pos: vec3f, @location(1) color: vec4f) -> LineOut {
    return LineOut(view.clip * vec4f(pos, 1.0), color);
}
@fragment fn line_fs(i: LineOut) -> @location(0) vec4f { return i.color; }
