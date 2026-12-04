// Shared map shader: one geometry, many projections.
// Vertices carry relative lon/lat in degrees (lon - lon0); projection happens here.
// Close views (modes 2 and 3, `local.rs`) carry coordinates already worked
// out on the CPU relative to a point near the view: projected units on the
// flat map, gnomonic coordinates (planet radii) on the globe.

struct View {
    view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,      // globe camera position (unit sphere at origin)
    center: vec4<f32>,       // 2D: cx, cy (projected units), zoom (px/unit), lon0 (deg)
    viewport: vec4<f32>,     // width px, height px, mode (0 = 2D, 1 = globe), projection id
    light: vec4<f32>,        // globe light direction
    line_color: array<vec4<f32>, 15>,
    line_width: array<vec4<f32>, 15>,
    // globe, close up: the frame's origin, east and north (unit vectors)
    axes: array<vec4<f32>, 3>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> colors: array<vec4<f32>>;

const PI: f32 = 3.14159265358979;
const DEG: f32 = 0.0174532925199433;
const MERC_MAX: f32 = 1.48442223;  // 85.0511 degrees

fn project2d(ll: vec2<f32>) -> vec2<f32> {
    let lon = ll.x * DEG;
    let lat = ll.y * DEG;
    let p = u32(view.viewport.w);
    if (p == 1u) {
        let l = clamp(lat, -MERC_MAX, MERC_MAX);
        return vec2<f32>(lon, log(tan(PI * 0.25 + l * 0.5)));
    }
    if (p == 2u) {
        return vec2<f32>(lon, 1.25 * log(tan(PI * 0.25 + 0.4 * lat)));
    }
    if (p == 3u) {
        // Equal Earth
        let a1 = 1.340264; let a2 = -0.081106; let a3 = 0.000893; let a4 = 0.003796;
        let t = asin(0.8660254 * sin(lat));
        let t2 = t * t;
        let t6 = t2 * t2 * t2;
        let x = 2.0 * 1.7320508 * lon * cos(t) / (3.0 * (9.0 * a4 * t6 * t2 + 7.0 * a3 * t6 + 3.0 * a2 * t2 + a1));
        let y = t * (a1 + a2 * t2 + t6 * (a3 + a4 * t2));
        return vec2<f32>(x, y);
    }
    return vec2<f32>(lon, lat);
}

fn sphere(ll: vec2<f32>) -> vec3<f32> {
    let lon = (ll.x + view.center.w) * DEG;
    let lat = ll.y * DEG;
    return vec3<f32>(cos(lat) * sin(lon), sin(lat), cos(lat) * cos(lon));
}

// 0: flat map, 1: globe, 2: flat map close up, 3: globe close up
fn mode() -> u32 {
    return u32(view.viewport.z + 0.5);
}

fn is_globe() -> bool {
    let m = mode();
    return m == 1u || m == 3u;
}

fn is_local() -> bool {
    return mode() >= 2u;
}

// Globe close up: the position of the point at gnomonic coordinates `q`
// relative to the frame's origin o, normalize(o + v) - o with v = e qx + n qy,
// written without the difference of two near-equal numbers.
fn tangent(q: vec2<f32>) -> vec3<f32> {
    let o = view.axes[0].xyz;
    let v = view.axes[1].xyz * q.x + view.axes[2].xyz * q.y;
    let v2 = dot(q, q);
    let s = sqrt(1.0 + v2);
    return v / s - o * (v2 / (s * (1.0 + s)));
}

// A point on the unit sphere (for shading and the horizon).
fn world_of(ll: vec2<f32>) -> vec3<f32> {
    if (mode() == 3u) {
        return view.axes[0].xyz + tangent(ll);
    }
    return sphere(ll);
}

fn to_clip(ll: vec2<f32>) -> vec4<f32> {
    let m = mode();
    if (m == 3u) {
        // cam_pos: the origin less the eye; view_proj puts the eye at 0
        return view.view_proj * vec4<f32>(tangent(ll) + view.cam_pos.xyz, 1.0);
    }
    if (m == 1u) {
        return view.view_proj * vec4<f32>(sphere(ll), 1.0);
    }
    var p = ll;
    if (m == 0u) {
        p = project2d(ll);
    }
    let xy = (p - view.center.xy) * view.center.z / (view.viewport.xy * 0.5);
    return vec4<f32>(xy, 0.0, 1.0);
}

// Globe: is a surface point on the visible hemisphere? (A close view is
// cut to its window, all of it in sight.)
fn visible(world: vec3<f32>) -> bool {
    return !is_globe() || is_local() || dot(normalize(world), view.cam_pos.xyz) >= 1.0;
}

fn shade(world: vec3<f32>) -> f32 {
    if (!is_globe()) {
        return 1.0;
    }
    return 0.72 + 0.28 * max(dot(normalize(world), normalize(view.light.xyz)), 0.0);
}

struct FillOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
};

@vertex
fn vs_fill(@location(0) ll: vec2<f32>, @location(1) slot: u32) -> FillOut {
    var o: FillOut;
    o.color = colors[slot];
    if (is_globe()) {
        o.world = world_of(ll);
        o.pos = to_clip(ll);
    } else {
        o.pos = to_clip(ll);
    }
    return o;
}

@fragment
fn fs_fill(i: FillOut) -> @location(0) vec4<f32> {
    if (!visible(i.world)) {
        discard;
    }
    let s = shade(i.world);
    return vec4<f32>(i.color.rgb * s * i.color.a, i.color.a);
}

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
    @location(2) across: f32,
    @location(3) half_width: f32,
    // screen offset from the view's centre (px), and 1 for a coast band
    @location(4) screen: vec2<f32>,
    @location(5) band: f32,
};

@vertex
fn vs_line(@builtin(vertex_index) vi: u32, @location(0) p0: vec2<f32>, @location(1) p1: vec2<f32>, @location(2) cls: u32) -> LineOut {
    var ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    var sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    var o: LineOut;
    o.color = view.line_color[cls];
    if (o.color.a == 0.0 || view.line_width[cls].x <= 0.0) {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    var c0: vec4<f32>;
    var c1: vec4<f32>;
    if (is_globe()) {
        let a = world_of(p0);
        let b = world_of(p1);
        // Segments are at most two degrees long. The interpolated positions
        // have length at least cos(1°), so both endpoints this far behind
        // the horizon cannot produce a visible fragment.
        if (!is_local() && max(dot(a, view.cam_pos.xyz), dot(b, view.cam_pos.xyz)) < 0.9995) {
            o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return o;
        }
        c0 = to_clip(p0);
        c1 = to_clip(p1);
        o.world = mix(a, b, ends[vi]);
    } else {
        c0 = to_clip(p0);
        c1 = to_clip(p1);
    }
    let half = view.viewport.xy * 0.5;
    let s0 = c0.xy / c0.w * half;
    let s1 = c1.xy / c1.w * half;
    var dir = s1 - s0;
    let len = length(dir);
    if (len < 1e-6) {
        dir = vec2<f32>(1.0, 0.0);
    } else {
        dir = dir / len;
    }
    let nrm = vec2<f32>(-dir.y, dir.x);
    let hw = view.line_width[cls].x * 0.5;
    let w = hw + 1.0;  // anti-aliasing fringe
    let e = ends[vi];
    let sd = sides[vi];
    let s = mix(s0, s1, e) + dir * (e * 2.0 - 1.0) * hw + nrm * sd * w;
    let cw = mix(c0.w, c1.w, e);
    let cz = mix(c0.z / c0.w, c1.z / c1.w, e);
    o.pos = vec4<f32>(s / half * cw, cz * cw, cw);
    o.across = sd * w;
    o.half_width = hw;
    o.screen = s;
    o.band = select(0.0, 1.0, cls >= 9u);
    // a coast band closer to the flat map's left or right edge than its
    // own width would spill past the map: none there
    if (cls >= 9u && !is_globe()) {
        var near_edge = false;
        for (var k = 0; k < 2; k++) {
            let p = select(p1, p0, k == 0);
            let sp = select(s1, s0, k == 0);
            for (var side = -1.0; side < 2.0; side += 2.0) {
                let ce = to_clip(vec2<f32>(side * 180.0, p.y));
                let se = ce.xy / ce.w * half;
                if (abs(se.x - sp.x) < hw + 2.0) {
                    near_edge = true;
                }
            }
        }
        if (near_edge) {
            o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        }
    }
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    if (!visible(i.world)) {
        discard;
    }
    // coast bands stay on the globe
    if (i.band > 0.5 && is_globe() && length(i.screen) > view.light.w) {
        discard;
    }
    let a = clamp(i.half_width + 0.5 - abs(i.across), 0.0, 1.0) * i.color.a;
    return vec4<f32>(i.color.rgb * a, a);
}
