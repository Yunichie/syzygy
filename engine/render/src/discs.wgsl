@group(1) @binding(0) var body_map: texture_2d<f32>;
@group(1) @binding(1) var body_sampler: sampler;
@group(2) @binding(0) var ring_map: texture_2d<f32>;
@group(2) @binding(1) var ring_sampler: sampler;

const PI: f32 = 3.14159265;

struct Instance {
    @location(0) centre_px: vec2<f32>,
    @location(1) right_px: vec2<f32>,
    @location(2) up_px: vec2<f32>,
    @location(3) body_x: vec3<f32>,
    @location(4) body_y: vec3<f32>,
    @location(5) body_z: vec3<f32>,
    @location(6) axis_ratio: f32,
    @location(7) sun_body: vec3<f32>,
    @location(8) lit_linear: vec3<f32>,
    @location(9) night_linear: vec3<f32>,
    @location(10) sky_linear: vec3<f32>,
    @location(11) alpha: f32,
    @location(12) shading: f32,
    @location(13) ring: vec2<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) radius_px: f32,
    @location(2) @interpolate(flat) body_x: vec3<f32>,
    @location(3) @interpolate(flat) body_y: vec3<f32>,
    @location(4) @interpolate(flat) body_z: vec3<f32>,
    @location(5) @interpolate(flat) axis_ratio: f32,
    @location(6) @interpolate(flat) sun_body: vec3<f32>,
    @location(7) @interpolate(flat) lit_linear: vec3<f32>,
    @location(8) @interpolate(flat) night_linear: vec3<f32>,
    @location(9) @interpolate(flat) sky_linear: vec3<f32>,
    @location(10) @interpolate(flat) alpha: f32,
    @location(11) @interpolate(flat) shading: f32,
    @location(12) @interpolate(flat) ring: vec2<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 2.0 - 1.0;
    let radii_px = vec2<f32>(length(instance.right_px), length(instance.up_px));
    out.at = corner * (max(instance.ring.y, 1.0) + 1.0 / radii_px);
    let at_px = instance.centre_px + out.at.x * instance.right_px + out.at.y * instance.up_px;
    let clip = at_px * 2.0 / view.viewport_px - 1.0;
    out.position = vec4<f32>(clip.x, -clip.y, 0.0, 1.0);
    out.radius_px = min(radii_px.x, radii_px.y);
    out.body_x = instance.body_x;
    out.body_y = instance.body_y;
    out.body_z = instance.body_z;
    out.axis_ratio = instance.axis_ratio;
    out.sun_body = instance.sun_body;
    out.lit_linear = instance.lit_linear;
    out.night_linear = instance.night_linear;
    out.sky_linear = instance.sky_linear;
    out.alpha = instance.alpha;
    out.shading = instance.shading;
    out.ring = instance.ring;
    return out;
}

fn light(to_sun: f32, to_viewer: f32, shading: f32) -> f32 {
    if shading < 0.5 {
        return 1.0;
    }
    let sunlit = max(to_sun, 0.0);
    if shading > 1.5 {
        return sunlit;
    }
    return min(2.0 * sunlit / max(sunlit + to_viewer, 1e-4), 1.0);
}

fn encoded(color: vec3<f32>) -> vec3<f32> {
    if view.encode_srgb > 0.5 {
        return linear_to_srgb(color);
    }
    return color;
}

fn ring_at(radius: f32, ring: vec2<f32>) -> vec4<f32> {
    let width = max(ring.y - ring.x, 1e-3);
    let step = max(fwidth(radius), 1e-6);
    let texel = textureSample(ring_map, ring_sampler, vec2<f32>((radius - ring.x) / width, 0.5));
    let edges = clamp((radius - ring.x) / step + 0.5, 0.0, 1.0) * clamp((ring.y - radius) / step + 0.5, 0.0, 1.0);
    return vec4<f32>(texel.rgb, select(0.0, texel.a * edges, ring.y > 0.0));
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let unflatten = vec3<f32>(1.0, 1.0, 1.0 / in.axis_ratio);
    let across = vec3<f32>(in.at, 0.0);
    let to_viewer = vec3<f32>(in.body_x.z, in.body_y.z, in.body_z.z);
    let on_screen = vec3<f32>(dot(in.body_x, across), dot(in.body_y, across), dot(in.body_z, across));
    let start = unflatten * on_screen;
    let ray = unflatten * to_viewer;
    let a = dot(ray, ray);
    let b = dot(ray, start);
    let q = b * b - a * (dot(start, start) - 1.0);
    let coverage = clamp((1.0 - sqrt(max(1.0 - q / a, 0.0))) * in.radius_px + 0.5, 0.0, 1.0);
    let height = (sqrt(max(q, 0.0)) - b) / a;
    let on_sphere = start + height * ray;
    let normal = normalize(unflatten * on_sphere);

    let tilt = max(abs(to_viewer.z), 1.0 / in.radius_px);
    let ring_height = -on_screen.z / select(-tilt, tilt, to_viewer.z >= 0.0);
    let ring_point = vec3<f32>(on_screen.xy + ring_height * to_viewer.xy, 0.0);
    let ring_radius = length(ring_point);
    let ring_texel = ring_at(ring_radius, in.ring);
    let ring_alpha = in.alpha * ring_texel.a * abs(to_viewer.z) / tilt;
    let sun = unflatten * in.sun_body;
    let sunward = dot(ring_point, sun);
    let miss = sqrt(max(ring_radius * ring_radius - sunward * sunward / max(dot(sun, sun), 1e-6), 0.0));
    let in_sun = select(clamp((miss - 1.0) * in.radius_px + 0.5, 0.0, 1.0), 1.0, sunward >= 0.0);
    let ring_lit = in_sun * select(0.3, 1.0, in.sun_body.z * to_viewer.z > 0.0);
    let ring_color = encoded(in.sky_linear + mix(in.night_linear, in.lit_linear, ring_lit) * ring_texel.rgb);

    let surface = on_sphere * vec3<f32>(1.0, 1.0, in.axis_ratio);
    let sun_height = select(-1.0, 1.0, in.sun_body.z >= 0.0) * max(abs(in.sun_body.z), 1e-3);
    let shade = ring_at(length(surface.xy - surface.z / sun_height * in.sun_body.xy), in.ring).a;
    let lit = light(dot(normal, in.sun_body), dot(normal, to_viewer), in.shading)
        * (1.0 - select(0.0, shade, surface.z * sun_height < 0.0));
    let map_at = vec2<f32>(
        0.5 + atan2(on_sphere.y, on_sphere.x) / (2.0 * PI),
        0.5 - asin(clamp(on_sphere.z, -1.0, 1.0)) / PI,
    );
    let map_level = log2(f32(textureDimensions(body_map).x) / (2.0 * PI * in.radius_px));
    let texel = textureSampleLevel(body_map, body_sampler, map_at, map_level).rgb;
    let color = encoded(in.sky_linear + mix(in.night_linear, in.lit_linear, lit) * texel);
    let alpha = in.alpha * coverage;

    let planet = vec4<f32>(color * alpha, alpha);
    let ring = vec4<f32>(ring_color * ring_alpha, ring_alpha);
    if ring_height > height {
        return ring + planet * (1.0 - ring_alpha);
    }
    return planet + ring * (1.0 - alpha);
}
