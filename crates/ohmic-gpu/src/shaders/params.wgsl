// Shared by every kernel. `guard_key` is always written as zero by the host. The shader compiler
// cannot know that, which is what makes `guard` in guard_on.wgsl opaque to it.
struct Params {
    size: u32,
    count: u32,
    guard_key: u32,
    tiny_pivot: f32,
}

@group(0) @binding(0) var<uniform> params: Params;
