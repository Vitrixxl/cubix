// The ground: a calm field in the theme's hue, lighter at the top left, drawn straight into the frame (surface.rs).

struct Scene {
    res: vec4<f32>,               // target width, height (physical px), output in linear colour (1) or as is (0)
    colours: array<vec4<f32>, 4>, // the ground and three fields of colour, from the theme (sRGB)
};

@group(0) @binding(0) var<uniform> scene: Scene;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn glow(uv: vec2<f32>, at: vec2<f32>, reach: f32) -> f32 { return 1.0 - smoothstep(0.0, reach, length(uv - at)); }

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = frag.xy / scene.res.xy;
    var c = scene.colours[0].rgb;
    c = mix(c, scene.colours[1].rgb, glow(uv, vec2<f32>(0.12, 0.0), 0.9) * 0.75);
    c = mix(c, scene.colours[2].rgb, glow(uv, vec2<f32>(0.95, 1.05), 0.8) * 0.6);
    c = mix(c, scene.colours[3].rgb, glow(uv, vec2<f32>(0.05, 1.0), 0.6) * 0.35);
    // A little noise against banding on the large soft gradients.
    c += vec3<f32>((fract(sin(dot(frag.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5) / 255.0);
    if scene.res.z > 0.5 {
        let lo = c / 12.92;
        let hi = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
        c = select(hi, lo, c <= vec3<f32>(0.04045));
    }
    return vec4<f32>(c, 1.0);
}
