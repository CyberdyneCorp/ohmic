# GPU batches

`ohmic-gpu` solves many small, equally sized linear systems on a GPU through `wgpu` 31: Vulkan on
NVIDIA and AMD, Metal on Macs. It is groundwork. No simulation uses it yet, and it does not
evaluate devices.

**No part of this has run on a real GPU.** The machine it was written on has none.

## Run the probe

```sh
cargo run --release -p ohmic-gpu --example probe
```

Run it on each computer with a GPU and send back everything it prints. It finds every Vulkan and
Metal adapter, and for each one prints what it supports and one `PASS` or `FAIL` per check:

| Check | Needed? | Meaning of a failure |
| --- | --- | --- |
| Plain WGSL | no | The driver reorders or fuses arithmetic. Expected on many GPUs |
| Pass-through MSL without fast maths (Metal only) | no | Apple's pragmas do not work as documented here |
| Guarded WGSL | **yes** | Double-float numbers cannot be used on this GPU |
| Batch solver, 64-bit floats (where supported) | **yes** | Some answers were wrong or missing |
| Batch solver, double-float | **yes** | The same |

The exit status is 0 when every GPU can be used, 1 when one cannot, and 2 when there is no GPU.
Software emulations such as llvmpipe are tested too, but labelled, and never count as a GPU.

## Which hardware needs what

| Hardware | Interface | Numbers |
| --- | --- | --- |
| NVIDIA, AMD | Vulkan | 64-bit floats where the driver offers them, otherwise double-float |
| Apple | Metal | Double-float: Metal has no 64-bit floats |
| Intel | Vulkan | The same rule. Several models have no 64-bit floats |
| None, or emulation only | | An error. Nothing falls back to the CPU in silence |

A Vulkan driver (NVIDIA's or Mesa's) must be installed on Linux. On Windows the same card also
appears through Direct3D 12 and OpenGL; those are not searched, because `wgpu` offers no 64-bit
floats there.

## Double-float arithmetic

A number is the sum of two `f32`, which gives about 14 digits within the range of `f32`. The low
word holds the rounding error of the high one. In exact arithmetic that error is zero, so a
compiler that rearranges a formula may delete it.

The shader (`shaders/df.wgsl`) and the Rust reference (`df.rs`, `df_math.rs`) do the same steps
in the same order, so their results can be compared bit for bit. Two rules make that possible:

- **Only add, subtract and multiply.** WGSL requires those to round correctly. It allows `/`,
  `sqrt`, `exp`, `log` and `fma` to differ between GPUs. Reciprocals therefore start from an
  integer estimate, followed by Newton steps, and products use a split, not `fma`.
- **Every rounded result is guarded.** WGSL says that "an implementation may reassociate
  operations" and may fuse them. The guard turns the number into an integer, combines it with a
  key read from a buffer, and turns it back. The key is always zero, which the compiler cannot
  know, so it cannot simplify across the guard. It costs one integer operation per result.

| Operation | Largest error found, in units of 2⁻⁴⁸ (3.6e-15) | Tested range |
| --- | --- | --- |
| add | 2.4 | 2⁻⁶⁰ to 2⁶⁰, without heavy cancellation |
| multiply | 3.6 | 2⁻⁵⁰ to 2⁶⁰ |
| divide | 2.4 | 2⁻⁴⁹ to 2⁴⁹, and divisors at 2¹²⁴ |
| square root | 2.7 | 2⁻⁹⁵ to 2¹²⁶ |
| exponential | below 3e-14 + 4e-15 · \|x\| relative | -68 to 88.7 |
| logarithm | below 3e-14 relative | 2⁻¹⁰⁰ to 2¹²⁷ |

Results smaller than about 2⁻¹⁰² (2e-31) lose digits, because their low word becomes subnormal.
GPUs may flush subnormal numbers to zero, so such results can also differ between devices.

### Metal and fast maths

| Statement | Source |
| --- | --- |
| Fast maths is on unless turned off, and allows reordering and fusing | [Metal Shading Language Specification 4.1](https://developer.apple.com/metal/Metal-Shading-Language-Specification.pdf), section 1.6.3; [`fastMathEnabled`](https://developer.apple.com/documentation/metal/mtlcompileoptions/fastmathenabled) |
| `wgpu` never sets a maths mode, for its own shaders or for pass-through ones | `wgpu-hal` 31.0.1, `metal/device.rs` |
| `#pragma METAL fp math_mode(safe)` turns reordering off for one source, but still permits fusing within an expression | Specification, section 1.6.3 |
| `#pragma METAL fp contract(off)` turns fusing off | Specification, section 1.6.3 |
| Which system versions honour the pragmas | Not stated. The matching compiler options need Xcode 16, macOS 15. **Unverified** |
| Pass-through shaders receive no buffer lengths | `wgpu-hal` 31.0.1, `metal/device.rs`. Our probe uses arrays of fixed length |

The solver uses the guarded route, which needs neither the pragmas nor pass-through shaders. The
probe measures the pragmas as well, because they would remove the cost of the guard. Creating a
pass-through shader is the only `unsafe` call in the crate. It is in the probe example, not in
the library.

## Batch solver

`GpuSolver` and `CpuSolver` implement the same trait, `BatchSolver`.

1. The CPU scales the rows and columns of each system by powers of two, which is exact. All
   entries then lie near one, inside the range of `f32`.
2. The GPU eliminates with partial pivoting, one system per invocation.
3. The CPU checks each answer in `f64` against the system as given. It accepts a componentwise
   backward error up to 1e-11: the answer then solves a system whose coefficients differ by no
   more than that.
4. The CPU solves again whatever fails, was called singular, or never ran. It refines its own
   answer if needed.

Each system gets a status that names the processor that solved it, or says that it is singular,
not finite, or too inaccurate. Unverified numbers are never returned. With double-float numbers
the solver first runs the guarded probe and refuses a device that fails it.

Batches are split to respect the largest buffer and storage binding, the number of workgroups and
32-bit indices. Two caps of our own can be changed in `GpuSolverOptions`: 64 MiB and 64 million
multiply-subtract steps in one dispatch, because systems reset a GPU that is busy for too long.
The second cap is a guess until it is measured.

## What is proved and what is not

| Claim | Evidence |
| --- | --- |
| Shaders equal the Rust reference, given exact IEEE arithmetic | Automatic test: an interpreter runs the translated shader, bit for bit, with and without flushing of subnormals |
| Shaders are valid and translate to SPIR-V and Metal source | Automatic test with `naga`. Apple's compiler has not seen the result |
| Calls to `wgpu` follow its rules; wrong or missing answers are found and replaced | Automatic test on the no-op backend, which never runs a shader |
| Plain WGSL is **not** safe on Vulkan either | By hand, on two software drivers: llvmpipe lost the low word in most operations, SwiftShader failed in the exponential |
| Guarded WGSL keeps every bit under those optimisers | The same runs: 32,768 results on each driver |
| Both solvers agree with the CPU | The same runs: sizes 1 to 64, up to 300,000 systems |
| Guarded WGSL is exact on NVIDIA, AMD and Apple GPUs | **Not proved.** Needs the probe |
| Strict pass-through works on Metal | **Not proved.** The call has never succeeded anywhere |
| The GPU is faster than the CPU | **Not measured** |

To repeat the software runs, point the Vulkan loader at the driver's description file, for example
`VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`, and run the probe.

A passing probe is strong evidence, not a proof: a driver may compile another shader differently.
That is why step 3 checks every answer.
