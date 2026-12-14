// The world behind 2D panels that blur it: a gaussian over a
// half-size copy of the frame, horizontal then vertical, and the copy of the frame back into
// the target.

struct Params {
    // xy: the step between taps in source texels, z: the deviation in taps
    step: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> params: Params;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the whole target.
@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> VertexOut {
    var out: VertexOut;
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    out.clip = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    out.uv = p;
    return out;
}

@fragment
fn fs_blur(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(src));
    let sigma = max(params.step.z, 0.5);
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var k = -8; k <= 8; k++) {
        let w = exp(-f32(k * k) / (2.0 * sigma * sigma));
        sum += textureSampleLevel(src, src_sampler, in.uv + params.step.xy * texel * f32(k), 0.0) * w;
        weights += w;
    }
    return vec4<f32>((sum / weights).rgb, 1.0);
}

@fragment
fn fs_blit(in: VertexOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(src, src_sampler, in.uv, 0.0);
}
