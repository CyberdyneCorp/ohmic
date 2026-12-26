/** What expressions know: functions and constants with their meaning. */

export const FUNCTIONS: [name: string, syntax: string, summary: string][] = [
  ["abs", "abs(x)", "Absolute value"],
  ["sqrt", "sqrt(x)", "Square root"],
  ["sqr", "sqr(x)", "Square"],
  ["exp", "exp(x)", "Exponential"],
  ["ln", "ln(x)", "Natural logarithm"],
  ["log", "log(x)", "Natural logarithm, not that of base 10"],
  ["log10", "log10(x)", "Logarithm of base 10"],
  ["sin", "sin(x)", "Sine of radians"],
  ["cos", "cos(x)", "Cosine of radians"],
  ["tan", "tan(x)", "Tangent of radians"],
  ["asin", "asin(x)", "Arc sine"],
  ["acos", "acos(x)", "Arc cosine"],
  ["atan", "atan(x)", "Arc tangent"],
  ["atan2", "atan2(y, x)", "Angle of the point (x, y)"],
  ["sinh", "sinh(x)", "Hyperbolic sine"],
  ["cosh", "cosh(x)", "Hyperbolic cosine"],
  ["tanh", "tanh(x)", "Hyperbolic tangent"],
  ["asinh", "asinh(x)", "Inverse hyperbolic sine"],
  ["acosh", "acosh(x)", "Inverse hyperbolic cosine"],
  ["atanh", "atanh(x)", "Inverse hyperbolic tangent"],
  ["min", "min(a, b)", "The smaller value"],
  ["max", "max(a, b)", "The larger value"],
  ["pow", "pow(a, b)", "a to the power b"],
  ["pwr", "pwr(a, b)", "|a| to the power b, with the sign of a"],
  ["sgn", "sgn(x)", "-1, 0 or 1"],
  ["u", "u(x)", "1 above zero, 0 below"],
  ["u2", "u2(x)", "x limited to 0 ... 1"],
  ["uramp", "uramp(x)", "x above zero, 0 below"],
  ["floor", "floor(x)", "The next whole number down"],
  ["ceil", "ceil(x)", "The next whole number up"],
  ["nint", "nint(x)", "The nearest whole number"],
  ["int", "int(x)", "The whole part"],
  ["limit", "limit(x, low, high)", "x between two limits"],
  ["if", "if(condition, yes, no)", "One of two values"],
  ["table", "table(x, x1, y1, x2, y2, ...)", "Straight lines between points"],
  ["pwl", "pwl(x, x1, y1, x2, y2, ...)", "Straight lines between points"],
  ["ddt", "ddt(x)", "The derivative by time, in expressions of elements"],
  ["idt", "idt(x, start)", "The integral over time, in expressions of elements. sdt is the same"],
  ["sdt", "sdt(x, start)", "The integral over time, in expressions of elements"],
  ["eq0", "eq0(x)", "1 if x is 0"],
  ["ne0", "ne0(x)", "1 if x is not 0"],
  ["gt0", "gt0(x)", "1 if x is above 0"],
  ["lt0", "lt0(x)", "1 if x is below 0"],
  ["ge0", "ge0(x)", "1 if x is 0 or above"],
  ["le0", "le0(x)", "1 if x is 0 or below"],
];

/** Functions that draw a random number when the netlist is read. */
export const RANDOM_FUNCTIONS: [name: string, syntax: string, summary: string][] = [
  ["agauss", "agauss(nominal, variation, sigma)", "Gaussian, with a deviation of variation/sigma"],
  ["gauss", "gauss(nominal, variation, sigma)", "Gaussian, with the variation relative to the nominal value"],
  ["aunif", "aunif(nominal, variation)", "Even between nominal-variation and nominal+variation"],
  ["unif", "unif(nominal, variation)", "Even, with the variation relative to the nominal value"],
];

export const CONSTANTS: [name: string, summary: string][] = [
  ["pi", "3.14159..."],
  ["e", "2.71828..."],
  ["hertz", "The frequency of small signals in .ac, .noise and .sp; 0 at an operating point"],
  ["temper", "The circuit temperature in degrees Celsius"],
];

const NAMES = new Set([...FUNCTIONS, ...RANDOM_FUNCTIONS].map(([name]) => name));

export function isFunction(name: string): boolean {
  return NAMES.has(name);
}
