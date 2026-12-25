// Double-float numbers for lu.wgsl.
alias Real = vec2<f32>;

fn real_magnitude(a: Real) -> Real {
    if a.x < 0.0 {
        return df_neg(a);
    }
    return a;
}

fn real_greater(a: Real, b: Real) -> bool {
    return a.x > b.x || (a.x == b.x && a.y > b.y);
}

fn real_from(x: f32) -> Real {
    return vec2<f32>(x, 0.0);
}

fn real_sub_mul(a: Real, b: Real, c: Real) -> Real {
    return df_sub(a, df_mul(b, c));
}

fn real_div(a: Real, b: Real) -> Real {
    return df_div(a, b);
}
