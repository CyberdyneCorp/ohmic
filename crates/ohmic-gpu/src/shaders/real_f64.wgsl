// Native 64-bit numbers for lu.wgsl.
alias Real = f64;

fn real_magnitude(a: Real) -> Real {
    return abs(a);
}

fn real_greater(a: Real, b: Real) -> bool {
    return a > b;
}

fn real_from(x: f32) -> Real {
    return f64(x);
}

fn real_sub_mul(a: Real, b: Real, c: Real) -> Real {
    return a - b * c;
}

fn real_div(a: Real, b: Real) -> Real {
    return a / b;
}
