// The 2D overlay (HUD sprites, fills, VGUI2 glyphs) in screen pixels, origin top-left
// (docs/re/client-hud.md §2.3).

struct Screen {
    // xy: width, height in pixels
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(3) @binding(0) var tex_sampler: sampler;
// The blurred world (backdrop quads only).
@group(2) @binding(0) var blurred: texture_2d<f32>;
@group(2) @binding(1) var blurred_sampler: sampler;

struct VertexIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = vec4<f32>(in.pos.x / screen.size.x * 2.0 - 1.0, 1.0 - in.pos.y / screen.size.y * 2.0, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

// Untextured fills.
@fragment
fn fs_flat(in: VertexOut) -> @location(0) vec4<f32> {
    return in.color;
}

// GL_MODULATE.
@fragment
fn fs_textured(in: VertexOut) -> @location(0) vec4<f32> {
    return textureSample(tex, tex_sampler, in.uv) * in.color;
}

// Panorama's canvases in linear light: the texel as it is (premultiplied linear light, an sRGB
// texture decoding it), the target's sRGB view blending it premultiplied and encoding it; light
// with no alpha (an additive panel's) still adds.
@fragment
fn fs_linear(in: VertexOut) -> @location(0) vec4<f32> {
    return textureSample(tex, tex_sampler, in.uv) * in.color;
}

// SPR_DrawHoles: alpha test (GL_NOTEQUAL 0).
@fragment
fn fs_holes(in: VertexOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, tex_sampler, in.uv) * in.color;
    if (c.a == 0.0) {
        discard;
    }
    return c;
}

// The blurred world behind the quad, through the alpha of its mask texture.
@fragment
fn fs_backdrop(in: VertexOut) -> @location(0) vec4<f32> {
    let world = textureSample(blurred, blurred_sampler, in.clip.xy / screen.size.xy);
    let mask = textureSample(tex, tex_sampler, in.uv).a;
    return vec4<f32>(world.rgb, mask * in.color.a);
}

// The same in linear light (the target's sRGB view blending and encoding it, premultiplied as
// the panels' images over it): the blurred world's encoded texels decoded, times the mask.
@fragment
fn fs_backdrop_linear(in: VertexOut) -> @location(0) vec4<f32> {
    let world = textureSample(blurred, blurred_sampler, in.clip.xy / screen.size.xy).rgb;
    let linear = select(pow((world + 0.055) / 1.055, vec3(2.4)), world / 12.92, world <= vec3(0.04045));
    let a = textureSample(tex, tex_sampler, in.uv).a * in.color.a;
    return vec4<f32>(linear * a, a);
}
