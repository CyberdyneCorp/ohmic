// Runs one double-float operation, chosen by `params.size`, on every case. The arrays have a fixed
// length because wgpu 31 does not pass buffer lengths to Metal pass-through shaders.
@group(0) @binding(1) var<storage, read_write> cases: array<vec4<f32>, 4096>;
@group(0) @binding(2) var<storage, read_write> results: array<vec2<f32>, 4096>;

@compute @workgroup_size(64)
fn run_probe(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.count {
        return;
    }
    let a = cases[i].xy;
    let b = cases[i].zw;
    var r = vec2<f32>(0.0, 0.0);
    switch params.size {
        case 0u: { r = two_sum(a.x, b.x); }
        case 1u: { r = two_prod(a.x, b.x); }
        case 2u: { r = df_add(a, b); }
        case 3u: { r = df_mul(a, b); }
        case 4u: { r = df_div(a, b); }
        case 5u: { r = df_sqrt(a); }
        case 6u: { r = df_exp(a); }
        case 7u: { r = df_log(a); }
        default: {}
    }
    results[i] = r;
}
