// Hides a rounded result from the optimiser. WGSL allows reassociation and fusing, and Metal's
// default maths mode does both. Neither can cross an integer operation with an unknown operand.
fn guard(x: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(x) ^ params.guard_key);
}
