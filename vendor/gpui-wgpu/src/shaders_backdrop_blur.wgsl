// Backdrop blur: the dual Kawase blur Wayland compositors such as niri and umbriel use,
// over a copy of what's drawn under a rounded rectangle, then the compositor's noise,
// saturation, brightness and contrast.

struct Blur {
    // The rectangle, in device pixels: x, y, width, height.
    rect: vec4<f32>,
    // The size of the frame, in device pixels.
    frame: vec2<f32>,
    // How far apart each pass samples, and the radius of the rectangle's
    // top corners.
    offset: f32,
    radius: f32,
    noise: f32,
    saturation: f32,
    brightness: f32,
    contrast: f32,
    // How much of the blur shows over the sharp picture, as the panel above it fades.
    amount: f32,
    // The radius of its bottom corners.
    bottom_radius: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;
// The sharp copy, for mixing back in while the blur fades.
@group(0) @binding(3) var sharp: texture_2d<f32>;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

fn corner(index: u32) -> vec2<f32> {
    return vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
}

// The whole of a pass's target, for the passes between the copy and the frame.
@vertex
fn vs_pass(@builtin(vertex_index) index: u32) -> Varyings {
    let c = corner(index);
    var out: Varyings;
    out.position = vec4<f32>(c * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.uv = c;
    return out;
}

// The rectangle in the frame, for drawing the result back.
@vertex
fn vs_rect(@builtin(vertex_index) index: u32) -> Varyings {
    let c = corner(index);
    let pixel = blur.rect.xy + c * blur.rect.zw;
    var out: Varyings;
    out.position = vec4<f32>(pixel / blur.frame * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.uv = c;
    return out;
}

fn half_pixel() -> vec2<f32> {
    return 0.5 / vec2<f32>(textureDimensions(source)) * blur.offset;
}

fn take(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(source, source_sampler, uv, 0.0);
}

@fragment
fn fs_down(in: Varyings) -> @location(0) vec4<f32> {
    let h = half_pixel();
    var sum = take(in.uv) * 4.0;
    sum += take(in.uv - h);
    sum += take(in.uv + h);
    sum += take(in.uv + vec2<f32>(h.x, -h.y));
    sum += take(in.uv - vec2<f32>(h.x, -h.y));
    return sum / 8.0;
}

fn up(uv: vec2<f32>) -> vec4<f32> {
    let h = half_pixel();
    var sum = take(uv + vec2<f32>(-h.x * 2.0, 0.0));
    sum += take(uv + vec2<f32>(-h.x, h.y)) * 2.0;
    sum += take(uv + vec2<f32>(0.0, h.y * 2.0));
    sum += take(uv + vec2<f32>(h.x, h.y)) * 2.0;
    sum += take(uv + vec2<f32>(h.x * 2.0, 0.0));
    sum += take(uv + vec2<f32>(h.x, -h.y)) * 2.0;
    sum += take(uv + vec2<f32>(0.0, -h.y * 2.0));
    sum += take(uv + vec2<f32>(-h.x, -h.y)) * 2.0;
    return sum / 12.0;
}

@fragment
fn fs_up(in: Varyings) -> @location(0) vec4<f32> {
    return up(in.uv);
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

@fragment
fn fs_composite(in: Varyings) -> @location(0) vec4<f32> {
    // Outside the rounded corners, the frame stays as it was.
    let local = in.position.xy - blur.rect.xy;
    let half_size = blur.rect.zw * 0.5;
    let radius = select(blur.radius, blur.bottom_radius, local.y > half_size.y);
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(local - half_size) - (half_size - vec2<f32>(r));
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
    if distance > 0.0 {
        discard;
    }
    let color = up(in.uv);
    var rgb = color.rgb / max(color.a, 0.0001);
    rgb = (rgb - vec3<f32>(0.5)) * blur.contrast + vec3<f32>(0.5);
    rgb = rgb * blur.brightness;
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma), rgb, blur.saturation);
    rgb = rgb + (hash(in.position.xy) - 0.5) * blur.noise;
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let blurred = vec4<f32>(rgb * color.a, color.a);
    let original = textureSampleLevel(sharp, source_sampler, in.uv, 0.0);
    return mix(original, blurred, clamp(blur.amount, 0.0, 1.0));
}
