/** The random functions of analog code, for files that end in `.va` or `.vams`. */

import type { LanguageReference } from "./systemverilog";

type Row = [words: string, syntax: string, summary: string, template: string];

/** Each distribution, and its form with whole numbers. The seed is an integer variable that each call changes. */
const RANDOM: Row[] = [
  [
    "$rdist_normal $dist_normal",
    "$rdist_normal(seed, mean, deviation)",
    "A random number from the bell curve, such as for parts that are not quite equal. $dist_normal gives a whole number.",
    "$rdist_normal(${seed}, ${0}, ${1})",
  ],
  [
    "$rdist_uniform $dist_uniform",
    "$rdist_uniform(seed, start, end)",
    "A random number between two others, all equally likely. $dist_uniform gives a whole number.",
    "$rdist_uniform(${seed}, ${0}, ${1})",
  ],
  [
    "$rdist_exponential $dist_exponential",
    "$rdist_exponential(seed, mean)",
    "The time to the next event, if events come at any time. $dist_exponential gives a whole number.",
    "$rdist_exponential(${seed}, ${1})",
  ],
  [
    "$rdist_poisson $dist_poisson",
    "$rdist_poisson(seed, mean)",
    "How many events happen, if they come at any time. The mean is 500 at most.",
    "$rdist_poisson(${seed}, ${1})",
  ],
  [
    "$rdist_erlang $dist_erlang",
    "$rdist_erlang(seed, stages, mean)",
    "The time to the last one of several events. $dist_erlang gives a whole number.",
    "$rdist_erlang(${seed}, ${2}, ${1})",
  ],
  [
    "$rdist_chi_square $dist_chi_square",
    "$rdist_chi_square(seed, degrees)",
    "The chi-square distribution with whole degrees of freedom. $dist_chi_square gives a whole number.",
    "$rdist_chi_square(${seed}, ${3})",
  ],
  [
    "$rdist_t $dist_t",
    "$rdist_t(seed, degrees)",
    "Student's t distribution with whole degrees of freedom. $dist_t gives a whole number.",
    "$rdist_t(${seed}, ${3})",
  ],
  [
    "$random $arandom",
    "$random(seed)",
    "Any whole number of 32 bits with a sign, the same in each run. All calls without a seed share one.",
    "$random(${seed})",
  ],
];

export const VERILOG_A: readonly LanguageReference[] = RANDOM.map(([words, syntax, summary, template]) => ({
  ...{ words: words.split(" "), level: "expression", syntax, summary, template },
}));

export const findAnalogWord = (word: string): LanguageReference | undefined =>
  VERILOG_A.find(({ words }) => words.includes(word));
