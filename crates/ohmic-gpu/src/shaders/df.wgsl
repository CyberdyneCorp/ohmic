// Double-float arithmetic: a value is the unevaluated sum of two f32, high word first.
//
// Mirrors src/df.rs operation for operation. Only f32 add, subtract and multiply are used, because
// WGSL lets `/`, `sqrt`, `exp`, `log` and `fma` differ between GPUs. `guard` wraps every rounded
// result; the text around it is the same for the plain and the guarded route.

const QUIET_NAN: u32 = 0x7fc00000u;
const INFINITY: u32 = 0x7f800000u;
const SIGN: u32 = 0x80000000u;

fn two_sum(a: f32, b: f32) -> vec2<f32> {
    let s = guard(a + b);
    let bb = guard(s - a);
    let from_a = guard(a - guard(s - bb));
    let from_b = guard(b - bb);
    return vec2<f32>(s, guard(from_a + from_b));
}

fn quick_two_sum(a: f32, b: f32) -> vec2<f32> {
    let s = guard(a + b);
    return vec2<f32>(s, guard(b - guard(s - a)));
}

fn high_part(a: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(a) & 0xfffff000u);
}

fn two_prod(a: f32, b: f32) -> vec2<f32> {
    let p = guard(a * b);
    let ah = high_part(a);
    let al = guard(a - ah);
    let bh = high_part(b);
    let bl = guard(b - bh);
    let e1 = guard(guard(ah * bh) - p);
    let e2 = guard(e1 + guard(ah * bl));
    let e3 = guard(e2 + guard(al * bh));
    return vec2<f32>(p, guard(e3 + guard(al * bl)));
}

fn df_neg(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(-a.x, -a.y);
}

fn df_add(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let s = two_sum(a.x, b.x);
    let t = two_sum(a.y, b.y);
    let u = quick_two_sum(s.x, guard(s.y + t.x));
    return quick_two_sum(u.x, guard(u.y + t.y));
}

fn df_sub(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return df_add(a, df_neg(b));
}

fn df_mul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let p = two_prod(a.x, b.x);
    let cross_terms = guard(guard(a.x * b.y) + guard(a.y * b.x));
    return quick_two_sum(p.x, guard(p.y + cross_terms));
}

fn reciprocal(x: f32) -> f32 {
    let bits = bitcast<u32>(x);
    var r = bitcast<f32>((0x7ef311c7u - (bits & 0x7fffffffu)) | (bits & SIGN));
    for (var i = 0u; i < 3u; i++) {
        let e = guard(1.0 - guard(x * r));
        r = guard(r + guard(r * e));
    }
    return r;
}

fn df_div(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    if b.x == 0.0 {
        if a.x == 0.0 {
            return vec2<f32>(bitcast<f32>(QUIET_NAN ^ params.guard_key), 0.0);
        }
        let sign = (bitcast<u32>(a.x) ^ bitcast<u32>(b.x)) & SIGN;
        return vec2<f32>(bitcast<f32>(INFINITY | sign), 0.0);
    }
    let r = reciprocal(b.x);
    let q1 = guard(a.x * r);
    let rem1 = df_sub(a, df_mul(b, vec2<f32>(q1, 0.0)));
    let q2 = guard(rem1.x * r);
    let rem2 = df_sub(rem1, df_mul(b, vec2<f32>(q2, 0.0)));
    let q3 = guard(rem2.x * r);
    return df_add(quick_two_sum(q1, q2), vec2<f32>(q3, 0.0));
}

fn df_sqrt(a: vec2<f32>) -> vec2<f32> {
    if a.x == 0.0 {
        return a;
    }
    if a.x < 0.0 {
        return vec2<f32>(bitcast<f32>(QUIET_NAN ^ params.guard_key), 0.0);
    }
    var y = bitcast<f32>(0x5f3759dfu - (bitcast<u32>(a.x) >> 1u));
    for (var i = 0u; i < 3u; i++) {
        let e = guard(1.0 - guard(guard(a.x * y) * y));
        y = guard(y + guard(guard(0.5 * y) * e));
    }
    let half_y = guard(0.5 * y);
    let estimate = guard(a.x * y);
    let rem1 = df_sub(a, two_prod(estimate, estimate));
    let root = guard(estimate + guard(rem1.x * half_y));
    let rem2 = df_sub(a, two_prod(root, root));
    return quick_two_sum(root, guard(rem2.x * half_y));
}

// Multiplies by 2^k in two steps, so that k may reach 128 without the factor overflowing.
fn df_ldexp(a: vec2<f32>, k: i32) -> vec2<f32> {
    let half = k >> 1u;
    let f1 = bitcast<f32>(bitcast<u32>(half + 127) << 23u);
    let f2 = bitcast<f32>(bitcast<u32>(k - half + 127) << 23u);
    return vec2<f32>(guard(guard(a.x * f1) * f2), guard(guard(a.y * f1) * f2));
}

fn df_exp(a: vec2<f32>) -> vec2<f32> {
    if a.x > 88.72 {
        return vec2<f32>(bitcast<f32>(INFINITY ^ params.guard_key), 0.0);
    }
    if a.x < -87.3 {
        return vec2<f32>(0.0, 0.0);
    }
    let kf = floor(guard(guard(a.x * 1.442695) + 0.5));
    var r = df_sub(a, vec2<f32>(guard(kf * 0.69314575), 0.0));
    r = df_sub(r, two_prod(kf, 1.4286068e-6));
    r = df_sub(r, vec2<f32>(guard(kf * 5.497923e-14), 0.0));
    r = vec2<f32>(guard(r.x * 0.03125), guard(r.y * 0.03125));
    var p = vec2<f32>(0.0013888889, -3.3631094e-11);
    p = df_add(df_mul(p, r), vec2<f32>(0.008333334, -4.346172e-10));
    p = df_add(df_mul(p, r), vec2<f32>(0.041666668, -1.2417635e-9));
    p = df_add(df_mul(p, r), vec2<f32>(0.16666667, -4.967054e-9));
    p = df_add(df_mul(p, r), vec2<f32>(0.5, 0.0));
    p = df_add(df_mul(p, r), vec2<f32>(1.0, 0.0));
    p = df_mul(p, r);
    for (var i = 0u; i < 5u; i++) {
        let twice = vec2<f32>(guard(2.0 * p.x), guard(2.0 * p.y));
        p = df_add(twice, df_mul(p, p));
    }
    return df_ldexp(df_add(vec2<f32>(1.0, 0.0), p), i32(kf));
}

fn df_log(a: vec2<f32>) -> vec2<f32> {
    if a.x == 0.0 {
        return vec2<f32>(bitcast<f32>((INFINITY | SIGN) ^ params.guard_key), 0.0);
    }
    if a.x < 0.0 {
        return vec2<f32>(bitcast<f32>(QUIET_NAN ^ params.guard_key), 0.0);
    }
    // Adding the distance from sqrt(1/2) to 1 moves the exponent boundary to sqrt(1/2).
    let e = i32((bitcast<u32>(a.x) + 0x004afb0du) >> 23u) - 127;
    let m = df_ldexp(a, -e);
    let one = vec2<f32>(1.0, 0.0);
    let s = df_div(df_sub(m, one), df_add(m, one));
    let z = df_mul(s, s);
    var p = vec2<f32>(0.05263158, -3.9213582e-10);
    p = df_add(df_mul(p, z), vec2<f32>(0.05882353, -2.1913472e-10));
    p = df_add(df_mul(p, z), vec2<f32>(0.06666667, -3.4769376e-9));
    p = df_add(df_mul(p, z), vec2<f32>(0.07692308, -2.865608e-9));
    p = df_add(df_mul(p, z), vec2<f32>(0.09090909, -2.7093021e-9));
    p = df_add(df_mul(p, z), vec2<f32>(0.11111111, -8.278423e-10));
    p = df_add(df_mul(p, z), vec2<f32>(0.14285715, -6.386212e-9));
    p = df_add(df_mul(p, z), vec2<f32>(0.2, -2.9802323e-9));
    p = df_add(df_mul(p, z), vec2<f32>(0.33333334, -9.934108e-9));
    p = df_add(df_mul(p, z), one);
    p = df_mul(p, s);
    let mantissa_log = vec2<f32>(guard(2.0 * p.x), guard(2.0 * p.y));
    let ef = f32(e);
    let scale_log = df_add(vec2<f32>(guard(ef * 0.69314575), 0.0), two_prod(ef, 1.4286068e-6));
    let scale_log_tail = vec2<f32>(guard(ef * 5.497923e-14), 0.0);
    return df_add(df_add(scale_log, scale_log_tail), mantissa_log);
}
