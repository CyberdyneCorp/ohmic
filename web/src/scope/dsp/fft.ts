/** The discrete Fourier transform of real samples, for lengths that are powers of two. */

export interface Bins {
  real: Float64Array;
  imaginary: Float64Array;
}

/** cos and sin of 2 pi k / size for the first half turn, by size. */
const turns = new Map<number, Bins>();

function turn(size: number): Bins {
  const known = turns.get(size);
  if (known) return known;
  const half = size / 2;
  const table = { real: new Float64Array(half), imaginary: new Float64Array(half) };
  for (let k = 0; k < half; k++) {
    table.real[k] = Math.cos((2 * Math.PI * k) / size);
    table.imaginary[k] = -Math.sin((2 * Math.PI * k) / size);
  }
  turns.set(size, table);
  return table;
}

/** Puts every value at the index whose bits are in the opposite order. */
function reverseBits({ real, imaginary }: Bins): void {
  const size = real.length;
  for (let i = 1, j = 0; i < size; i++) {
    let bit = size >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j |= bit;
    if (i >= j) continue;
    [real[i], real[j]] = [real[j]!, real[i]!];
    [imaginary[i], imaginary[j]] = [imaginary[j]!, imaginary[i]!];
  }
}

/** Transforms complex values in place, without scaling. */
export function transform(values: Bins): void {
  const { real, imaginary } = values;
  const size = real.length;
  if (size < 1 || (size & (size - 1)) !== 0) throw new Error("the length must be a power of two");
  if (size === 1) return;
  reverseBits(values);
  const table = turn(size);
  for (let half = 1; half < size; half *= 2) {
    const stride = size / (2 * half);
    for (let start = 0; start < size; start += 2 * half) {
      for (let k = 0; k < half; k++) {
        const [a, b] = [start + k, start + k + half];
        const cos = table.real[k * stride]!;
        const sin = table.imaginary[k * stride]!;
        const re = real[b]! * cos - imaginary[b]! * sin;
        const im = real[b]! * sin + imaginary[b]! * cos;
        real[b] = real[a]! - re;
        imaginary[b] = imaginary[a]! - im;
        real[a] = real[a]! + re;
        imaginary[a] = imaginary[a]! + im;
      }
    }
  }
}

/**
 * The bins from zero to half the sampling rate, `size / 2 + 1` of them. Pairs of
 * samples are transformed as complex numbers, which halves the work.
 */
export function realTransform(samples: Float64Array): Bins {
  const size = samples.length;
  const half = size / 2;
  const packed = { real: new Float64Array(half), imaginary: new Float64Array(half) };
  for (let k = 0; k < half; k++) {
    packed.real[k] = samples[2 * k]!;
    packed.imaginary[k] = samples[2 * k + 1]!;
  }
  transform(packed);
  const table = turn(size);
  const bins = { real: new Float64Array(half + 1), imaginary: new Float64Array(half + 1) };
  for (let k = 0; k <= half; k++) {
    const [i, j] = [k % half, (half - k) % half];
    // The transforms of the even and of the odd samples.
    const evenRe = (packed.real[i]! + packed.real[j]!) / 2;
    const evenIm = (packed.imaginary[i]! - packed.imaginary[j]!) / 2;
    const oddRe = (packed.imaginary[i]! + packed.imaginary[j]!) / 2;
    const oddIm = (packed.real[j]! - packed.real[i]!) / 2;
    const cos = k === half ? -1 : table.real[k]!;
    const sin = k === half ? 0 : table.imaginary[k]!;
    bins.real[k] = evenRe + oddRe * cos - oddIm * sin;
    bins.imaginary[k] = evenIm + oddRe * sin + oddIm * cos;
  }
  return bins;
}
