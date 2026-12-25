// Gaussian elimination with partial pivoting, one member of the batch per invocation. Mirrors
// `eliminate` in src/dense/elimination.rs.
//
// Entry (row, column) of member m sits at (row * size + column) * count + m, so neighbouring
// invocations read neighbouring memory. The right-hand sides follow all matrices in the same way
// and are replaced by the solutions.
@group(0) @binding(1) var<storage, read_write> system: array<Real>;
@group(0) @binding(2) var<storage, read_write> outcome: array<u32>;

fn entry(row: u32, column: u32, member: u32) -> u32 {
    return (row * params.size + column) * params.count + member;
}

fn rhs(row: u32, member: u32) -> u32 {
    return entry(params.size, row, member);
}

fn swap_values(i: u32, j: u32) {
    let kept = system[i];
    system[i] = system[j];
    system[j] = kept;
}

fn pivot_row(k: u32, member: u32) -> u32 {
    var row = k;
    var best = real_magnitude(system[entry(k, k, member)]);
    for (var i = k + 1u; i < params.size; i++) {
        let candidate = real_magnitude(system[entry(i, k, member)]);
        if real_greater(candidate, best) {
            row = i;
            best = candidate;
        }
    }
    return row;
}

fn swap_rows(k: u32, row: u32, member: u32) {
    for (var j = k; j < params.size; j++) {
        swap_values(entry(k, j, member), entry(row, j, member));
    }
    swap_values(rhs(k, member), rhs(row, member));
}

fn eliminate_below(k: u32, member: u32) {
    let pivot = system[entry(k, k, member)];
    for (var i = k + 1u; i < params.size; i++) {
        let factor = real_div(system[entry(i, k, member)], pivot);
        for (var j = k + 1u; j < params.size; j++) {
            let at = entry(i, j, member);
            system[at] = real_sub_mul(system[at], factor, system[entry(k, j, member)]);
        }
        let at = rhs(i, member);
        system[at] = real_sub_mul(system[at], factor, system[rhs(k, member)]);
    }
}

fn substitute_back(member: u32) {
    for (var step = 0u; step < params.size; step++) {
        let i = params.size - 1u - step;
        var value = system[rhs(i, member)];
        for (var j = i + 1u; j < params.size; j++) {
            value = real_sub_mul(value, system[entry(i, j, member)], system[rhs(j, member)]);
        }
        system[rhs(i, member)] = real_div(value, system[entry(i, i, member)]);
    }
}

// Writes 0 when solved, or 1 + k when column k has no usable pivot.
@compute @workgroup_size(64)
fn solve_batch(@builtin(global_invocation_id) id: vec3<u32>) {
    let member = id.x;
    if member >= params.count {
        return;
    }
    for (var k = 0u; k < params.size; k++) {
        let row = pivot_row(k, member);
        let best = real_magnitude(system[entry(row, k, member)]);
        if !real_greater(best, real_from(params.tiny_pivot)) {
            outcome[member] = k + 1u;
            return;
        }
        if row != k {
            swap_rows(k, row, member);
        }
        eliminate_below(k, member);
    }
    substitute_back(member);
    outcome[member] = 0u;
}
