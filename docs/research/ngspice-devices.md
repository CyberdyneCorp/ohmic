# ngspice devices and extensions: inventory

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Source: `<ref>/ngspice`, commit `69fd6d47` (2026-12-21, NEWS top entry "Ngspice-47", CMake reports 47+). Paths below are relative to that tree. RustSpice coverage is in the RustSpice audits, not here.

How to read this document:

- Counts of lines, parameters, terminals and code models were extracted by script from the source.
- Demand, effort and route are my judgement. Effort is code size and difficulty, not calendar time: S < 300 lines of model core, M 300-1500, L 1500-5000, XL > 5000.
- "Native" means a clean Rust model written from the published equations, with the C used as reference for limiting, defaults and constants. "OSDI" means load a compiled Verilog-A module.
- Items marked **[unverified]** come from general knowledge, not from this source tree.
- License comments are an engineering reading of the files, not legal advice.

## 1. Main results

1. There are 57 device directories, about 463,000 lines of C, 51 of them in the default build. Five CIDER devices and `ndev` need configure switches (`dev.c:142-209`; `configure.ac:150-151,290-291`); `ind` provides two devices (L and K).
2. `DEVICES` is out of date and must not be used as the feature list:

| `DEVICES` says | Source says |
|---|---|
| HICUM L2 2.4 is built in, Q level 8, `devices/hicum2` (line 370 on) | The directory does not exist, it is not in `dev.c`, and Q accepts only levels 0-2, 4, 9 (`inpdomod.c:557`). HICUM is reachable only through OSDI (`README_OSDI.md` shows `osdi_bind bjt 8 hicumL2.osdi`) |
| VBIC has no excess phase and no thermal network | Both are there: `vbicsetup.c:478` (self-heating), `:507-510` (nodes xf1, xf2), 5 terminals including `temp` (`vbic.c:197-203`) |
| BSIM4 is 4.8.0 | 4.8.3 (`bsim4/b4ld.c:2`) |
| BSIMSOI is 4.3.1 | Default version 4.4 (`bsimsoi/b4soiset.c:124`) |
| SOI3 is 2.6 | STAG 2.7 (`soi3/soi3load.c:2`) |
| Diode has level 1 only | Levels 1, 3 and 6; level 6 is JUNCAP2 200.6 (`dio/diosetup.c:39-55`, `dio/diojc2.c:2`) |
| (nothing) | Native N-port `nport` with up to 512 terminals (`nport/nportdefs.h:36`) |
| "more than 100" XSPICE models | 81 in the build lists (`src/xspice/icm/*/modpath.lst`), plus 6 example sources in `src/xspice/examples`, 4 of which repeat `xtraevt` |

3. `inpdomod.c` also names device types that no longer exist: MOS level 7 (`:758`), MOS level 15 / BSIM5 (`:811`), and `poly` (`:1088`). They always give an error.
4. COPYING is incomplete. See section 3. The important cases are the BSIM terms files, ECL-2.0 on BSIM4 4.8.3, the HiSIM notices, the SOI3 licence, NXP JUNCAP2, and two GPL-2.0-or-later VPI files.
5. The old `.out` tests are not run by `make check`, and the compact model QA always exits 0. I ran both; section 8 has the measured result. Only part of the reference data can be used directly.

## 2. Device inventory

Dispatch: the first letter selects the parser in `inppas2.c:98-258`; `.model` type and `level=`/`version=` select the device in `inpdomod.c:503-1135`. Level bindings to OSDI (`osdi_bind`) take precedence over built-in levels for M, Q and D (`inpdomod.c:535, 571, 706`).

"Internal unknowns" counts the possible `CKTmkVolt`/`CKTmkCur` calls in the setup file; most are created only when series resistance, self-heating, NQS or RF networks are active. "load+eval" excludes AC, pole-zero and sensitivity loads. "Full" means OP, DC, tran, AC and pz are registered in the `SPICEdev` table, plus noise where the device has any. Distortion exists only in bjt, bsim1, dio, jfet, mes, mos1/2/3/9 and vdmos.

| Dir | Card, level, version | Terminals | Internal unknowns (max) | Lines total / load+eval | Params inst / model | License of the C source | State in ngspice | Demand | Effort | Route |
|---|---|---|---|---|---|---|---|---|---|---|
| `res` | R | 2 | 0 | 1705 / 71 | 17 / 22 | BSD-3 (UCB) | full | Critical | S | Native |
| `cap` | C | 2 | 0 | 1734 / 87 | 14 / 19 | BSD-3 (UCB) | full | Critical | S | Native |
| `ind` | L, K (IND + MUT devices) | 2 (K: 0) | 1 branch | 2699 / 132 | 15 / 10 | BSD-3 (UCB) | full | Critical | S | Native |
| `asrc` | B; also behavioural R/L/C, E/G expressions | 2 | 1 branch | 1210 / 128 | 9 / 0 | BSD-3 (UCB) | full | Critical | M (expression AD is the work) | Native |
| `vsrc` | V | 2 | 1 branch + 1 (RF port) | 2906 / 484 | 24 / 0 | BSD-3 (UCB) | full | Critical | M | Native |
| `isrc` | I | 2 | 0 | 1738 / 470 | 20 / 0 | BSD-3 (UCB) | full | Critical | M | Native; share waveform code with V |
| `vccs` | G | 4 | 0 | 866 / 41 | 3 / 0 | BSD-3 (UCB) | full | Critical | S | Native |
| `vcvs` | E | 4 | 1 branch | 940 / 43 | 2 / 0 | BSD-3 (UCB) | full | Critical | S | Native |
| `cccs` | F | 2 (+ sensed V) | 0 | 851 / 40 | 4 / 0 | BSD-3 (UCB) | full | Critical | S | Native |
| `ccvs` | H | 2 (+ sensed V) | 1 branch | 917 / 43 | 3 / 0 | BSD-3 (UCB) | full | Critical | S | Native |
| `sw` | S, `.model sw` | 4 | 0 | 1033 / 189 | 4 / 5 | BSD-3 (UCB) | full | High | S | Native |
| `csw` | W, `.model csw` | 2 (+ sensed V) | 0 | 1033 / 150 | 3 / 5 | BSD-3 (UCB) | full | High | S | Native |
| `tra` | T (lossless) | 4 | 4 (2 V + 2 branch-like) | 1270 / 150 | 10 / 0 | BSD-3 (UCB) | no noise, no pz | High | S | Native |
| `ltra` | O, `.model ltra` | 4 | 2 | 4660 / 860 | 5 / 16 | BSD-3 (UCB) | no noise, no pz | Medium | M | Native |
| `txl` | Y, `.model txl` | 2 (+ ref) | 2 branch | 2567 / 683 | 3 / 6 | BSD-3 (UCB), KSPICE origin | no noise/pz | Low | M | Native, late |
| `cpl` | P, `.model cpl` | 2N (N <= 8) | 0 | 4014 / 921 | 4 / 7 | BSD-3 (UCB), KSPICE origin | DC/tran only: no AC, noise or pz | Low | M | Native, late |
| `urc` | U, `.model urc` | 3 | expands to R/C/D ladder | 764 / 0 | 2 / 7 | BSD-3 (UCB) | macro, no load function | Low | S | Native: expand at elaboration |
| `nport` | N, `.model nport(file=)` | ports + ref, max 512 | state only | 1124 / 213 | 0 / 2 | no header: default BSD-3 | no noise, no pz; not in DEVICES | Medium-High (RF) | M | Native |
| `dio` | D level 1, 3, 6 (JUNCAP2 200.6) | 2 (+ dT) | 3 | 5974 / 951 | 20 / 93 | BSD-3 (UCB); level 6 transcribes NXP/CEA-Leti source | full | Critical | M | Native for 1/3; level 6 by OSDI until its terms are cleared |
| `bjt` | Q level 0, 1, 2 | 4 (+ optional) | 4 | 9503 / 995 | 11 / 143 | BSD-3 (UCB) | full | Critical | M | Native |
| `vbic` | Q level 4, 9 (VBIC 1.2, self-heating and excess phase present) | 5 | 9 | 9799 / 4139 | 8 / 129 | BSD-3 (UCB) | no distortion | Medium-High (SiGe, IHP) | L | Native second wave; OSDI as cross-check |
| `jfet` | J level 0, 1 | 3 | 2 | 3730 / 535 | 8 / 26 | BSD-3 (UCB), (c) Sydney Univ. mods | full | High | S-M | Native |
| `jfet2` | J level 2 (Parker-Skellern) | 3 | 2 | 2460 / 331 | 8 / ~40 (jfet2parm.h) | BSD-3 (UCB) + Macquarie Univ. "All rights reserved" | no pz, no distortion | Low-Medium | S-M | Native from the published model |
| `mes` | Z level 0, 1 (Statz) | 3 | 2 | 3760 / 499 | 5 / 17 | BSD-3 (UCB) | full | Low-Medium | S-M | Native |
| `mesa` | Z level 2, 3, 4 | 3 | 5 | 3576 / 993 | 8 / 67 | Ytterdal/Lee/Shur/Fjeldly 1993 "All rights reserved"; COPYING says BSD-3 | no noise | Low | M | Native, legacy tier |
| `hfet1` | Z level 5 | 3 | 5 | 3309 / 803 | 7 / 67 | BSD-3 (UCB) via MacSpice | no noise | Low | M | Native, legacy tier |
| `hfet2` | Z level 6 | 3 | 2 | 2240 / 471 | 7 / 39 | BSD-3 (UCB) + Ytterdal et al. | no noise | Low | S-M | Native, legacy tier |
| `mos1` | M level 0, 1 | 4 | 2 | 7755 / 941 | 18 / 36 | BSD-3 (UCB) | full | Critical | M | Native |
| `mos2` | M level 2 | 4 | 2 | 9160 / 1404 | 18 / 43 | BSD-3 (UCB) | full; DEVICES: obsolete | Medium (old libraries) | M | Native |
| `mos3` | M level 3 | 4 | 2 | 8652 / 1268 | 18 / 50 | BSD-3 (UCB) | full | High (power subcircuits) | M | Native |
| `mos6` | M level 6 | 4 | 2 | 3594 / 956 | 18 / 41 | BSD-3 (UCB) | **no AC, noise or pz** (mos6init.c) | Low | S | Native, MOS1 framework |
| `mos9` | M level 9 | 4 | 2 | 8586 / 1283 | 18 / 48 | BSD-3 (UCB) | full; near copy of MOS3 (81 of ~1200 normalised load lines differ) | Low | S | Native: MOS3 variant, not a new device |
| `vdmos` | `.model vdmos/vdmosn/vdmosp`, no level | 5 (d g s Tj Tcase) | 9 | 6037 / 1111 | 8 / 75 | BSD-3 (UCB) | full | High (power electronics) | M | Native |
| `bsim1` | M level 4 | 4 | 2 | 7816 / 1329 | 14 / 81 | BSD-3 (UCB) | DEVICES: obsolete | Low | M | Native, legacy tier |
| `bsim2` | M level 5 | 4 | 2 | 5605 / 1344 | 14 / 137 | BSD-3 (UCB) | DEVICES: obsolete | Low | M | Native, legacy tier |
| `bsim3v0` | M level 8/49, version 3.0 | 4 (+ charge) | 3 | 9552 / 1934 | 12 / 354 | BSD-3 (UCB) header | DEVICES: obsolete | Low | M | Version switch in native BSIM3, last |
| `bsim3v1` | M level 8/49, version 3.1 | 4 (+ charge) | 3 | 10757 / 2443 | 12 / 367 | BSD-3 (UCB) header | DEVICES: obsolete | Low | M | Version switch in native BSIM3, last |
| `bsim3v32` | M level 8/49, version 3.2.x (to 3.2.4) | 4 (+ charge) | 3 | 14176 / 3512 | 15 / 428 | UCB BSIM terms (file in dir) | active | High (180 nm+ kits) | L | Native: one BSIM3 core with version switch |
| `bsim3` | M level 8/49, version 3.3.0 (default) | 4 (+ charge) | 3 | 13744 / 3191 | 19 / 429 | UCB BSIM terms (file in dir) | active | High | L | Native |
| `bsim4v5` | M level 14/54, versions 4.0-4.5 | 4 (+ charge) | 8 | 24142 / 5239 | 37 / 759 | UCB BSIM terms (file in dir) | active; used for old cards such as version 4.5 | High | L | Native: version switch in BSIM4 core |
| `bsim4v6` | M level 14/54, version 4.6 | 4 (+ charge) | 8 | 25944 / 5415 | 37 / 837 | UCB BSIM terms (file in dir) | active | Medium-High | S after v7 | Native: version switch |
| `bsim4v7` | M level 14/54, version 4.7 | 4 (+ charge) | 8 | 27209 / 5574 | 38 / 893 | UCB BSIM terms (file in dir) | active | High | S after v6 | Native: version switch |
| `bsim4` | M level 14/54, version 4.8 (code is 4.8.3, default) | 4 (+ charge) | 8 | 27834 / 5561 | 44 / 898 | **ECL-2.0** headers in 20 files; not listed in COPYING | active | Critical | XL | Native |
| `bsimsoi` | M level 10/58 (code default version 4.4) | 4-7 | ~11 + debug nodes | 32975 / 11277 | 38 / 915 | UCB BSIM terms (file in dir) | active | Medium | XL | OSDI |
| `bsim3soi_pd` | M level 57 | 4-7 | ~5 + debug nodes | 15789 / 4146 | 25 / 470 | UCB BSIM terms (file in dir) | DEVICES: obsolete | Low | L | Defer; map to BSIMSOI via OSDI only with a numeric check |
| `bsim3soi_fd` | M level 55 | 4-7 | ~4 + ~45 debug nodes | 13884 / 3550 | 16 / 393 | UCB BSIM terms (file in dir) | DEVICES: to be tested | Low | L | Defer / omit first release |
| `bsim3soi_dd` | M level 56 | 4-7 | ~5 + ~45 debug nodes | 14860 / 4460 | 16 / 393 | UCB BSIM terms (file in dir) | DEVICES: obsolete | Low | L | Defer / omit first release |
| `soi3` | M level 60 (STAG 2.7) | 6 | 7 | 8556 / 2607 | 25 / 87 | **DERA/UK MoD STAG licence** (README in dir) | no pz | Very low | L | **Omit** |
| `hisim2` | M level 68 (2.8.0) | 4 | 6 | 24816 / 9858 | 32 / 550 | Hiroshima/STARC notice | DEVICES: to be tested | Medium (Japan) | XL | OSDI |
| `hisimhv1` | M level 73, version 1.1/1.2 (1.2.4) | 4-6 | 9 | 23369 / 9186 | 38 / 610 | Hiroshima/STARC notice | DEVICES: to be tested | Medium | XL | OSDI |
| `hisimhv2` | M level 73, version 2.0-2.2 (2.2.0, default) | 4-6 | 9 | 29861 / 10328 | 38 / 740 | Hiroshima/STARC notice | DEVICES: to be tested | Medium-High (HV/LDMOS) | XL | OSDI |
| `numd` | D with `.model numd level=1` (1-D) | 2 | 0 (own mesh) | 1897 / 389 | 6 / 1 | BSD-3 (UCB) | CIDER build only (off by default) | Low | part of CIDER | CIDER decision |
| `numd2` | `.model numd level=2` (2-D) | 2 | 0 (own mesh) | 1947 / 398 | 7 / 1 | BSD-3 (UCB) | CIDER build only | Low | part of CIDER | CIDER decision |
| `nbjt` | Q with `.model nbjt level=1` (1-D) | 4 | 0 (own mesh) | 2302 / 513 | 6 / 1 | BSD-3 (UCB) | CIDER build only | Low | part of CIDER | CIDER decision |
| `nbjt2` | `.model nbjt level=2` (2-D) | 4 | 0 (own mesh) | 2280 / 502 | 7 / 1 | BSD-3 (UCB) | CIDER build only | Low | part of CIDER | CIDER decision |
| `numos` | M with `.model numos` (2-D) | 4 | 0 (own mesh) | 2759 / 640 | 8 / 1 | BSD-3 (UCB) | CIDER build only | Low | part of CIDER | CIDER decision |
| `ndev` | `.model ndev` (socket to an external solver) | up to 7 | 0 | 925 / 100 | 1 / 3 | "use as your wish" (public domain in COPYING) | off by default, experimental | Very low | S | **Omit** |

Device directories: 57. Total `.c`/`.h` lines: 463165.

### 2.1 Notes for the port

- **BSIM families are version variants.** Comparing load files after normalising prefixes: BSIM4 v7 to v6 differ in 184 lines of about 4,900, v6 to v5 in 479, v7 to 4.8 in 1,210 (much of it formatting, licence and JUNCAP changes). BSIM3 3.3 to 3.2.4 differ in 483 of about 3,000. One Rust core per family with an explicit version enum replaces six directories, 133,000 lines in total. BSIM3 3.0/3.1 are further apart (1,166 and 1,897 lines).
- **Exact version mapping:** 4.0-4.5 to `bsim4v5`, 4.6 to v6, 4.7 to v7, 4.8 or no version to `bsim4` (`inpdomod.c:792-808`); 3.0, 3.1, 3.2.x, 3.3 or none (`:766-783`); HiSIM_HV 1.1/1.2 and 2.0-2.2 (`:866-877`). An unmatched version is an error, not a fallback.
- **Shared mechanics in every nonlinear device:** instance geometry and multiplier `m`, `temp`/`dtemp`, `ic`, `off`, voltage limiting (`devsup.c`: pnjlim, fetlim, limvds and variants), bypass, convergence test, truncation error, `ask` output variables and SOA checks. Do these once in a device trait and derive macros. Parameter tables alone are 898 model and 44 instance inputs for BSIM4.
- **Derivatives:** use forward-mode dual numbers for new native models. ngspice's own JUNCAP2 does this (`juncap2.c:9-12`). The hand-written derivatives are a large part of the C and its error risk. The simulator must still allow a hand-optimised path for BSIM4.
- **Behavioural extras to preserve:** B-source expression derivatives, transient noise and random sources (TRNOISE, TRRANDOM), audio sources, external shared-library sources, RF port on V (`vsrc/vsrcload.c:97-457`).
- **Not all devices support all analyses.** `mos6` has no AC, noise or pz entry (`mos6/mos6init.c`); MESA and HFET have no noise; `cpl` has only DC/tran. Rust models with a common AD core can exceed ngspice at little cost.
- **PDK demand seen in the tree:** the SkyWater examples need a PDK library outside the tree, which uses BSIM4 cards **[unverified here]**, and the IHP examples load `psp103.osdi` and `psp103_nqs.osdi`. So OSDI is a must for open PDK support, not an optional extra.

### 2.2 Route summary

| Route | Devices |
|---|---|
| Native, first release | R, C, L/K, V, I, E, F, G, H, B, S, W, T, D levels 1/3, Q level 1, J level 1, M levels 1/3, VDMOS, BSIM3 (3.2.x, 3.3), BSIM4 (4.5-4.8) |
| Native, second wave | URC, LTRA, nport, M levels 2/6/9, JFET2, MES, VBIC, TXL, CPL |
| Native, legacy tier (parity only) | MESA, HFET1, HFET2, BSIM1, BSIM2, BSIM3 3.0/3.1 |
| OSDI | BSIMSOI, HiSIM2, HiSIM_HV 1 and 2, JUNCAP2, HICUM L0/L2, MEXTRAM, PSP, BSIM-BULK, BSIM-CMG, ASM-HEMT, EKV |
| Defer, then decide | BSIM3SOI PD/FD/DD, CIDER (5 devices) |
| Omit | SOI3 (licence, obsolete), NDEV (experimental socket interface) |

The user's stated goal is everything ngspice does. The "defer" and "omit" rows are exceptions to that goal and need the owner's decision; they should not be dropped silently. Moving BSIMSOI and HiSIM to OSDI also changes the user experience (an external compiled module is needed), and numerical equality between the published Verilog-A and the C code is **[unverified]**, as is the availability and licence of a Verilog-A source for each exact version.

## 3. License consequences

RustSpice and RustEDA are Apache-2.0 and Termite is MIT or Apache-2.0 (their LICENSE files). I assume the new project wants a permissive licence.

| Material | Licence found | Where | Consequence for a Rust port |
|---|---|---|---|
| Default ngspice, SPICE3, KSPICE, CIDER | Modified BSD (3 clause) | `COPYING:14-15, 51-79` | A translation is a derivative: allowed, keep copyright, conditions and disclaimer. Compatible with MIT/Apache-2.0 |
| BSIM3 3.2/3.3, BSIM4 4.5-4.7, all BSIM SOI | UCB terms: modify and redistribute; may not charge for the UCB code itself; must acknowledge the BSIM group in product documentation; reproduce notices | `bsim3/B3TERMS_OF_USE`, `bsim4v7/B4TERMS_OF_USE`, `bsimsoi/BsimTerms_use` | Not standard BSD and not named in COPYING, which calls everything unlisted BSD. A close translation carries these terms. Prefer an implementation from the manuals; record provenance |
| BSIM4 4.8.3 | Educational Community License 2.0 (20 files) | `bsim4/b4ld.c:14` | Permissive, Apache-2.0 style with a changed patent grant. The directory still also holds the old terms file. Best legal base for a native BSIM4: start from 4.8.3 and add older version branches |
| HiSIM2, HiSIM_HV 2 | Hiroshima/STARC notice, similar to the UCB terms | `hisim2/hsm2ld.c:19-53`, `hisimhv2/hsmhv2ld.c:19-56` | Same treatment; OSDI avoids translating the code |
| HiSIM_HV 1.2.4 | Similar, wording differs | `hisimhv1/hsmhveval.c:27-60` | Same |
| SOI3 (STAG) | DERA / UK MoD licence: use, copy, distribute "for their royalty free use on the same licence terms", English law | `soi3/README` | Not a normal open source licence, and not listed in COPYING. Do not port |
| MESA, HFET2, JFET2 core | Headers say "All rights reserved" (Ytterdal et al. 1993; Macquarie Univ.) | `mesa/mesaload.c:2`, `jfet2/psmodel.c:4-5` | ngspice treats them as BSD, but the headers give no grant. Write from the published equations |
| JUNCAP2 | "Transcription of ... (c) NXP Semiconductors / CEA-Leti", no licence statement | `devices/juncap2.c:6-9` | Unclear. Use OSDI, or check the PSP release terms first |
| XSPICE core and most code models | Public domain | `COPYING:36-41, 85-101` | Free to port |
| Newer code models (`d_process`, `sidiode`, `memristor`, `multi_input_pwl`, 5 `tlines`) | BSD-3 | file headers | Keep notices |
| `table2d`, `table3d`, `table/mada` | **GPL-2.0-or-later** | `table2D/cfunc.mod:6-24` | Do not translate or read while writing. Clean-room 2D/3D interpolation from numerical literature |
| `src/xspice/verilog/vpi.c`, `src/xspice/vhdl/ghdl_vpi.c` | **GPL-2.0-or-later**, not listed in COPYING | `vpi.c:2-18` | Do not port. Write own shims, or keep any reuse in a separate helper program |
| numparam, KLU, tclspice | LGPL-2 | `COPYING` list | Do not translate (relevant to other areas) |
| OSDI glue | MPL-2.0 (file level) | `src/osdi/*` headers | A translation of a file stays MPL-2.0 for that file. An own loader written from the ABI avoids this |
| Tests and examples | Modified BSD unless listed otherwise | `COPYING:14-15` ("test and example files") | Can be copied with notice. Individual model cards may have other owners; the files carry almost no headers |
| `examples/osdi/EKV2.6/ekv26_mod.va` | Contradictory header: "may not be copied or distributed" followed by ECL-2.0 | lines 7-20 | Do not redistribute; get it from the author's repository |

Process recommendation: a `PROVENANCE.md` with one row per model (equation source, files consulted, licence, notices), checked in CI.

## 4. XSPICE

### 4.1 Architecture

| Part | Where | Size | Rust equivalent |
|---|---|---|---|
| Code model preprocessor: `ifspec.ifs` tables + `cfunc.mod` macros to C | `src/xspice/cmpp` | ~7,000 lines | Not needed: a trait plus derive macro or const descriptor |
| Model interface (A device parser, load, setup, ask, trunc, noise) | `src/xspice/mif` | ~6,300 | Code model adapter over the device trait |
| Code model API | `src/xspice/cm` | ~2,200 | Context object passed to the model (no globals) |
| Event engine | `src/xspice/evt` | ~7,900 | Own crate, usable without the analog engine |
| 12-state digital type | `src/xspice/idn/idndig.c` | 361 | Enum + const resolution table |
| E/F/G/H POLY translation, convergence reports | `src/xspice/enh` | 678 | Parser-level transformation |
| Loadable `.cm` libraries | `dev.c` (`coreInfo`, `add_device`, `add_udn`) | | Statically built in. Binary compatibility with C `.cm` files is not advisable: it shares internal struct layouts |

Port types: v, vd, i, id, vnam, g, gd, h, hd, d, and user-defined (`miftypes.h:99-112`). Parameter types: boolean, integer, real, complex, string, and arrays. User-defined node types shipped: `int` and `real` (`icm/xtraevt/udnpath.lst`), each a table of create, copy, compare, resolve, invert, plot and print functions.

API functions a Rust model context needs: state allocation and lookup (analog, event), integrate, converge, temporary and permanent breakpoints, ramp factor, event queue, schedule output, not-converged, auto partial derivatives, irreversible marking, node probing, noise source registration, smoothing helpers, capacitance/inductance netlist meters (`cm/cm.c`, `cm/cmevt.c`, `cm/cmutil.c`, `cm/cmmeters.c`, `evt/evtload.c`).

Noise for code models is new in version 47: declarative through reserved parameter names, or programmatic (`mif/mifnoise.c:14-30`). Only `ota` ships with programmatic noise.

### 4.2 Code models (81)

Capabilities: AC = handles AC analysis explicitly; integ = uses the engine's integration; bkpt = sets analog breakpoints; events = self-schedules events. "-" for pure digital models is normal.

| Library | Model type | Description in source | Ports (type) | Params | Lines | Capabilities |
|---|---|---|---|---|---|---|
| analog | `climit` | controlled limiter block | in:v cntl_upper:v cntl_lower:v out:v | 6 | 265 | AC |
| analog | `divide` | divider block | num:v den:v out:v | 9 | 203 | AC |
| analog | `d_dt` | differentiator block | in:v out:v | 5 | 246 | AC, integ |
| analog | `gain` | A simple gain block | in:v out:v | 7 | 129 | AC |
| analog | `hyst` | hysteresis block | in:v out:v | 7 | 361 | AC |
| analog | `ilimit` | current limiter block | in:v pos_pwr:g neg_pwr:g out:g | 10 | 441 | AC |
| analog | `int` | integrator block | in:v out:v | 6 | 240 | AC, integ |
| analog | `limit` | limit block | in:v out:v | 6 | 202 | AC |
| analog | `mult` | multiplier block | in:v out:v | 4 | 178 | AC |
| analog | `multi_input_pwl` | multi_input_pwl block | in:vd out:vd | 3 | 254 | - |
| analog | `oneshot` | one-shot | clk:v cntl_in:v clear:v out:v | 11 | 566 | bkpt |
| analog | `pwl` | piecwise linear controlled source | in:v out:v | 5 | 572 | AC |
| analog | `sine` | controlled sine wave oscillator | cntl_in:v out:v | 4 | 229 | - |
| analog | `slew` | a simple slew rate follower block | in:v out:v | 2 | 300 | - |
| analog | `square` | controlled square wave oscillator | cntl_in:v out:v | 7 | 396 | bkpt |
| analog | `summer` | summer block | in:v out:v | 4 | 149 | AC |
| analog | `xfer` | AC transfer function block | in:v out:v | 7 | 338 | AC |
| analog | `s_xfer` | s-domain transfer function block | in:v out:v | 6 | 556 | AC, integ |
| analog | `triangle` | controlled triangle wave oscillator | cntl_in:v out:v | 5 | 341 | bkpt |
| analog | `filesource` | File Source | out:v | 7 | 647 | AC |
| analog | `delay` | analog delay line | in:v out:v cntrl:v | 5 | 283 | AC, integ |
| analog | `pwlts` | piecwise linear controlled source, time input | out:v | 5 | 364 | bkpt |
| analog | `astate` | analog state return | in:v out:v | 1 | 191 | AC |
| analog | `ota` | Operational Transconductance Amplifier with noise | inp:gd out:g | 10 | 110 | AC, noise |
| digital | `adc_bridge` | analog-to-digital converter node bridge | in:v out:d | 5 | 289 | events |
| digital | `dac_bridge` | digital-to-analog converter node bridge | in:d out:v | 6 | 565 | bkpt |
| digital | `bidi_bridge` | bidirectional digital/analog node bridge | a:g d:d dir:d | 18 | 445 | bkpt, events |
| digital | `d_and` | digital n-input and gate | in:d out:d | 5 | 237 | - |
| digital | `d_buffer` | digital one-bit-wide buffer | in:d out:d | 5 | 199 | - |
| digital | `d_dff` | digital d-type flip flop | data:d clk:d set:d reset:d out:d Nout:d | 10 | 679 | - |
| digital | `d_dlatch` | digital d-type latch | data:d enable:d set:d reset:d out:d Nout:d | 11 | 748 | - |
| digital | `d_fdiv` | digital frequency divider | freq_in:d freq_out:d | 6 | 245 | - |
| digital | `d_genlut` | digital n-input x m-output look-up table gate | in:d out:d | 5 | 401 | - |
| digital | `d_inverter` | digital one-bit-wide inverter | in:d out:d | 5 | 209 | - |
| digital | `d_jkff` | digital jk-type flip flop | j:d k:d clk:d set:d reset:d out:d Nout:d | 10 | 769 | - |
| digital | `d_lut` | digital n-input look-up table gate | in:d out:d | 4 | 269 | - |
| digital | `d_nand` | digital n-input nand gate | in:d out:d | 5 | 227 | - |
| digital | `d_nor` | digital n-input nor gate | in:d out:d | 5 | 237 | - |
| digital | `d_open_c` | digital one-bit-wide open-collector buffer | in:d out:d | 5 | 224 | - |
| digital | `d_open_e` | digital one-bit-wide open-emitter buffer | in:d out:d | 5 | 225 | - |
| digital | `d_or` | digital n-input or gate | in:d out:d | 5 | 233 | - |
| digital | `d_osc` | controlled digital oscillator | cntl_in:v out:d | 6 | 225 | bkpt, events |
| digital | `d_process` | digital process | in:d clk:d reset:d out:d | 8 | 596 | - |
| digital | `d_pulldown` | digital pulldown resistor | out:d | 1 | 133 | - |
| digital | `d_pullup` | digital pullup resistor | out:d | 1 | 129 | - |
| digital | `d_pwm` | duty cycle controlled digital oscillator | cntl_in:v out:d | 6 | 236 | bkpt, events |
| digital | `d_ram` | digital random-access memory | data_in:d data_out:d address:d write_en:d select:d | 7 | 944 | - |
| digital | `d_source` | digital signal source | out:d | 2 | 1212 | events |
| digital | `d_srff` | digital set-reset flip flop | s:d r:d clk:d set:d reset:d out:d Nout:d | 10 | 772 | - |
| digital | `d_srlatch` | digital sr-type latch | s:d r:d enable:d set:d reset:d out:d Nout:d | 11 | 834 | - |
| digital | `d_state` | digital state machine | in:d clk:d reset:d out:d | 7 | 2008 | - |
| digital | `d_tff` | digital toggle flip flop | t:d clk:d set:d reset:d out:d Nout:d | 10 | 704 | - |
| digital | `d_tristate` | digital one-bit-wide tristate buffer | in:d enable:d out:d | 5 | 458 | - |
| digital | `d_xnor` | digital n-input xnor gate | in:d out:d | 5 | 294 | - |
| digital | `d_xor` | digital n-input xor gate | in:d out:d | 5 | 285 | - |
| digital | `d_cosim` | Bridge to an irreversible digital model | d_in:d d_out:d d_inout:d | 6 | 736 | bkpt, events |
| xtradev | `aswitch` | analog switch | cntl_in:v out:gd | 6 | 200 | AC |
| xtradev | `capacitoric` | Capacitor with voltage initial condition | cap:hd | 2 | 89 | AC, integ |
| xtradev | `cmeter` | ATESSE 1 compatible capacitance meter | in:v out:v | 1 | 132 | - |
| xtradev | `core` | magnetic core | mc:gd | 12 | 504 | AC |
| xtradev | `inductoric` | Inductor with current initial condition | ind:gd | 2 | 87 | AC, integ |
| xtradev | `lcouple` | inductive coupling (for use with 'core' model) | l:hd mmf_out:hd | 1 | 236 | AC, integ |
| xtradev | `lmeter` | ATESSE 1 compatible inductance meter | in:v out:v | 1 | 132 | - |
| xtradev | `potentiometer` | potentiometer | r0:g wiper:g r1:g | 4 | 204 | AC |
| xtradev | `zener` | zener diode | z:gd | 7 | 372 | AC |
| xtradev | `memristor` | Memristor interface | memris:gd | 6 | 120 | AC, integ |
| xtradev | `sidiode` | simple diode | ds:gd | 9 | 241 | AC |
| xtradev | `pswitch` | analog PSPICE compatible switch | cntl_in:gd out:gd | 6 | 349 | AC |
| xtradev | `seegen` | single event effect generator | ctrl:v mon:v out:i | 12 | 328 | AC, bkpt |
| xtraevt | `d_to_real` | Node bridge from digital to real with enable | in:d enable:d out:real | 3 | 42 | - |
| xtraevt | `real_delay` | A Z ** -1 block working on real data | in:real clk:d out:real | 1 | 46 | - |
| xtraevt | `real_gain` | A gain block for event-driven real data | in:real out:real | 5 | 38 | events |
| xtraevt | `real_to_v` | Node bridge from real to analog voltage | in:real out:v | 2 | 78 | - |
| table | `table2d` | 2D table model | inx:v iny:v out:i | 5 | 781 | AC |
| table | `table3d` | 3D table model | inx:v iny:v inz:v out:i | 5 | 866 | AC |
| tlines | `mlin` | Microstrip line | port1:hd port2:hd V1sens:vd V2sens:vd | 11 | 203 | AC |
| tlines | `tline` | Generic transmission line | in:hd out:hd V1sens:vd V2sens:vd | 3 | 156 | AC |
| tlines | `cpline` | Generic transmission line | p1:hd p2:hd p3:hd p4:hd p1s:vd p2s:vd p3s:vd p4s:vd | 7 | 242 | AC |
| tlines | `cpmlin` | Generic transmission line | p1:hd p2:hd p3:hd p4:hd p1s:vd p2s:vd p3s:vd p4s:vd | 12 | 288 | AC |
| tlines | `msopen` | Microstrip open end | p1:gd | 10 | 153 | AC |
| spice2poly | `spice2poly` | 2G6 compatible polynomial controlled source | in:vd out:vd | 2 | 315 | AC |

Counts: analog 24, digital 32, xtradev 13, xtraevt 4, table 2, tlines 5, spice2poly 1.

| Group | Demand | Effort | Route |
|---|---|---|---|
| Logic gates, flip-flops, latches, tristate, pull-ups, `adc_bridge`, `dac_bridge`, `bidi_bridge` | High | M in total (one generic gate and one generic storage element) | Native |
| `d_source`, `d_state`, `d_lut`, `d_genlut`, `d_ram`, `d_osc`, `d_pwm`, `d_fdiv` | High | M; file formats matter | Native |
| Analog blocks (gain, limit, pwl, s_xfer, delay, ...) | High | M | Native |
| `pswitch`, `aswitch`, `zener`, `sidiode`, `spice2poly` | High: used by PSPICE compatibility translation | S-M | Native |
| `core`, `lcouple`, `potentiometer`, `memristor`, `seegen`, meters, `ota` | Medium | S-M | Native |
| `tline`, `cpline`, `mlin`, `cpmlin`, `msopen` (TLINE family) | Medium (RF) | M | Native, BSD-3 notice |
| `table2d`, `table3d` | Medium | M | Clean room (GPL source) |
| `d_process` (external process over pipes) | Low-Medium | S | Native; treat as executing a program from a netlist, so off by default |
| `d_cosim` | Medium-High | M-L | Own ABI-compatible loader, see 4.5 |

### 4.3 Event-driven algorithm

Data: static tables of event instances, nodes, ports, outputs and hybrids (models with both analog and event ports), and three queues: changed outputs, nodes to evaluate, instances to call (`evtiter.c:52-79`, `include/ngspice/evt.h`).

Event iteration, `EVTiter` (`evt/evtiter.c:84-296`), repeated until no output changes:

1. For each changed output, mark its node for evaluation.
2. For each such node, resolve multiple drivers with the type's `resolve`, compare with the old value, make the inverted copy if an input needs it, and queue all instances that read the node. In transient, append the value to the node history.
3. Call each queued instance.
4. More than `num_outputs + 1` passes is an error unless overridden by option (`evtinit.c:359`, `cktsopt.c:225-233`).

Operating point, `EVTop` (`evtop.c:74-190`): call all event instances, then alternate `EVTiter` and the analog solution (first a full `CKTop`, later `NIiter` with a `CKTop` fallback), then call hybrids; finish when no event output changed. Limit `num_hybrid_outputs + 1`. Option `noopalter` stops after one pass. DC sweep, AC and pss call the same routine.

Transient (`dctran.c:688-725, 895-915, 1011-1026`; summary comment `evtbackup.c:68-89`):

```
while analysis not finished:
    while next_event_time <= time + delta:
        dequeue events at that time; EVTiter
        if a model set an earlier breakpoint: shrink delta
    analog Newton solve at time + delta
    if converged:
        call hybrids (step pending); a hybrid may still reject the step
        truncation check; EVTaccept
    else:
        shrink delta; EVTbackup (restore node history, states, messages, queues)
```

Details that decide compatibility:

- The event time runs ahead of the accepted analog time by up to one step, so all event state needs rollback. ngspice uses linked lists with "last accepted" markers and removal times. In Rust, use append-only per-node histories with a commit index and arena allocation.
- Inertial behaviour is in the queue: a new event on an output removes all later pending events for that output (`evtqueue.c:82-150`). Eleven gate models also have an `inertial_delay` parameter with their own logic.
- Transient outputs are queued with the delay; delay 0 is accepted, negative is dropped with a message. Outside transient, outputs apply immediately and delays are ignored (`evtload.c:548-658`).
- Digital values are 3 states x 4 strengths (0, 1, U; strong, resistive, high impedance, undetermined). Driver resolution is a fixed 12x12 table applied from left to right (`idndig.c:120-185`). Copy the table as test data. A node starts as state 0 with strength undetermined, although the comment says unknown (`idndig.c:74-76`).
- `d_cosim` declares itself irreversible: it is called last, after all other hybrids had the chance to reject the step (`cm.c:733-790`).
- Automatic bridges: if a node name is on both sides, ngspice generates bridge netlist lines, with type, supply voltage and family rules (`evtcheck_nodes.c:32-110`, 817 lines). In Rust this should be an elaboration pass over the circuit graph, not text.

### 4.4 PSPICE U devices

`src/frontend/udevices.c` (4,631 lines) and `logicexp.c` (2,103) translate PSPICE digital primitives to XSPICE gates and flip-flops: gates and gate arrays, tristate gates, dff, jkff, dltch, srff, dlyline, pullup/pulldn, LOGICEXP and PINDLY. Not supported by ngspice: CONSTRAINT checks, RAM, ROM, STIM, PLA; timing is approximated (`udevices.c:14-32`). Demand High (74xx/40xx libraries). Effort M-L. Native, in the compatibility layer, with direct construction instead of text rewriting.

### 4.5 Co-simulation (`d_cosim`)

`d_cosim` loads a shared library that exports `Cosim_setup`; the interface is `struct co_info` with port counts, `step`, `in_fn`, `out_fn`, `cleanup` and arguments (`include/ngspice/cosim.h`). Shims exist for Verilator (`verilog/verilator_shim.cpp`), Icarus (`verilog/icarus_shim.c`, with a coroutine because vvp owns the main loop) and GHDL (`vhdl/ghdl_shim.c`). The user must build the library with external tools.

Recommendation: keep the small `co_info` C ABI in one unsafe crate, so existing Verilator shims work. Write own Icarus and GHDL shims, because `vpi.c` and `ghdl_vpi.c` are GPL. Not tested here: XSPICE was not built (no flex on this machine), and no Verilog or VHDL tool was tried.

## 5. OSDI and Verilog-A

Implemented by ngspice in `src/osdi`, about 3,470 lines, MPL-2.0.

| Feature | State | Evidence |
|---|---|---|
| ABI 0.3 (original OpenVAF), 0.4 and 0.5 (OpenVAF-reloaded) | Implemented | `osdiregistry.c:386-428`, legacy layouts in `osdilegacy.h` |
| DC, tran, AC, pz, noise (white, flicker, table), truncation, accept | Implemented | `osdiinit.c` device table; `osdi.h` noise types |
| Node collapse, internal nodes, limiting functions pnjlim, limvds, fetlim, limitlog | Implemented | `osdiregistry.c:457-460`; unknown functions give a warning |
| `absdelay` (transient delay) | Implemented for 0.5 | `osdiaccept.c:13-47`, tests in `tests/osdi/osdi-absdelay` |
| Distortion, SOA check, convergence test hook | Absent in the device table | `osdiinit.c` |
| N instances, `osdi`/`pre_osdi` command, `NGSPICE_OSDI_DIR` | Implemented | `inp2n.c`, `README_OSDI.md` |
| `osdi_bind` of M/Q/D levels with version, has, polarity, alias and ignore rules | Implemented | `inpdomod.c:15-500`, 15+ tests |
| Verilog-A compiler | **Not included**; external OpenVAF | `README_OSDI_howto` |
| Verilog-A model sources | Not included, except EKV 2.6 and two tiny examples | `examples/osdi` |

Models that `DEVICES` lists as tested through OSDI: BSIM-BULK 107, BSIM-CMG, HICUM L0, ASM-HEMT, VBIC, MEXTRAM 504/505, PSP 103.8, r2_cmc.

For the new simulator:

- An OSDI host is about M-L effort and gives access to all modern models. It outweighs any single native model after BSIM4 and should be on the critical path.
- It needs `dlopen` of native machine code and a C ABI, so it cannot be fully safe Rust. Put it in one crate; the rest of the workspace can forbid unsafe code. Loading a netlist-named library runs arbitrary code, so require an explicit allow setting.
- Support 0.4 and 0.5 first; add 0.3 if old binaries matter.
- The test suite needs a C compiler or a Rust `cdylib` that exports a dummy descriptor (ngspice does the former: `tests/osdi/dummy_modules.c`). A Rust cdylib keeps CI free of C.
- OpenVAF is a separate Rust program based on LLVM and GPL-3.0 **[unverified]**. Call it as an external program (`<our-cli> va build model.va`); do not link it into a permissively licensed binary.
- A pure Rust Verilog-A front end that generates Rust or interprets the model is a later research item, not required for parity.

## 6. CIDER

One- and two-dimensional drift-diffusion device simulation coupled to the circuit. Off by default (`configure.ac:150-151, 1269`).

| Part | Lines | Content |
|---|---|---|
| `ciderlib/oned` | 5,937 | 1-D Poisson and three-equation solver, AC admittance, projection |
| `ciderlib/twod` | 14,693 | 2-D Poisson, one-carrier and two-carrier solvers, surface mobility, contacts |
| `ciderlib/input` | 4,967 | 16 input cards: contact, doping, electrode, boundary, interface, x.mesh, y.mesh, method, mobility, models, physical, material, domain, region, options, output (`cards.c:28-46`) |
| `ciderlib/support` | 2,745 | Materials, recombination, mobility, integration, SUPREM-III import |
| Devices numd, numd2, nbjt, nbjt2, numos | 11,185 | Circuit interface |

Physics options: bandgap narrowing, temperature, concentration, field, transverse field and surface dependent mobility, SRH, concentration-dependent lifetime, Auger, local avalanche; materials Si, polysilicon, GaAs, oxide, nitride. Doping: uniform, linear, Gaussian, erfc, exponential, SUPREM-III and ASCII profiles.

There is no noise analysis for these devices. NEWS (version 46) says KLU works for DC, OP and tran only. There are no CIDER tests in `tests/`; only `examples/cider`. I built it and ran 8 examples: 7 finished with exit code 0 in at most 5 s, `diode/pindiode.cir` hit my 60 s limit.

Rating: demand Low (teaching and research), effort XL (about 28,000 + 11,000 lines, own sparse system per device, mesh generation, continuation). Licence BSD-3, so a port is allowed. Recommendation: last milestone, separate optional crate, 1-D first (numd, nbjt) and then 2-D. Do not let it shape the core, except that the device trait must allow a device to own a large internal state and to run an inner Newton loop.

## 7. Build switches and unusual items

| Item | State | Recommendation |
|---|---|---|
| `NDEV` | Off; opens a TCP connection to an external device simulator | Omit; OSDI or a plugin trait replaces it |
| `SENSE2` old sensitivity code (`*sld.c`, `*sacl.c`, `*sset.c` in many devices) | Off by default | Omit; the `.sens` analysis does not need it |
| OpenMP load for BSIM3 3.2/3.3, BSIM4 family, BSIMSOI, HiSIM2 and OSDI | On by default | Design parallel evaluation into the core: evaluate in parallel, stamp in a fixed order for reproducible results |
| Device bypass and `bindCSC` duplicate code for KLU | One file per device | Unnecessary with pre-resolved matrix handles |
| `DEVLIB` dynamic device libraries | "not yet usable" (`dev.c:283-284`) | Omit |

## 8. Tests and reference outputs

### 8.1 What upstream runs

`make check` runs `regression`, `xspice`, `osdi` and the compact model QA (`tests/Makefile.am:4-32`). The classic directories (bsim1, hfet, vbic, transmission, ...) are only packaged. The CMake file says that several have stale output and that `vbic/FG` does not terminate (`tests/CMakeLists.txt:40-50`); in my build FG did finish.

The comparison in `tests/bin/check.sh` is a text `diff` after `egrep -v` with fragments such as `ole`, `est` and `time`. It drops many lines and has no tolerance. Do not reuse it; write a numeric comparator.

The compact model driver `check_cmc.sh` / `run_cmc_check` returned exit code 0 for all 12 suites although every one had differences. Upstream CI therefore cannot detect model regressions this way.

### 8.2 Measurements

Setup: a copy of the tree built with GCC, Release, CIDER on, XSPICE off (no flex), sparse/KLU defaults, no FFTW. Results are for this build only. "Full scale error" is the largest absolute difference divided by the column maximum.

`ctest` with all directories: 76 of 129 pass. All `regression` and `osdi` tests pass. The 53 failures are all in the classic directories, mostly from text or time-point differences, so I compared the numbers:

| Group | Reference | Result against current ngspice | Use |
|---|---|---|---|
| bsim1, bsim2 DC | 1,002 rows each | <= 1.5e-6 | Good |
| bsim3soi FD/DD/PD `t3`, `t4`, `t5`, `inv2` DC | 251-1,806 rows | Exact or 1e-16, except PD `t4` with 16 % | Good, except PD `t4` |
| bsim3soi `RampVg2` tran | 1,029 rows | 0.25-1.2 % | Loose tolerance |
| hfet `id_vgs`, mesa, mesa11/14/15, mesinv, mes `subth`, jfet DC | 61-164 rows | <= 1.3e-4 | Good |
| polezero, 5 of 6 | 1-2 rows | <= 4e-6 | Good. `filt_bridge_t` has a different format |
| vbic `FG`, `FO`, `temp` DC | 101, 1,414, 101 rows | Exact | Good |
| vbic `noise_scale_test` | 126 rows | Not comparable | Regenerate |
| transmission `cpl_ibm2`, `cpl3_4_line` | 217, 1,018 rows | 1.7 %, 17 % | Regenerate; compare after interpolation |
| transmission `ltra*`, `txl*`, `mos6`, `hfet/inverter`, `general/*`, `resistance/res_array`, `transient`, vbic `CEamp`, `diffamp`, `sensitivity` | | Different row count | Netlists useful, outputs must be regenerated |
| general `rc`, `mosmem`, `diffpair`, `rca3040`, `fourbitadder`; mesa13, mesa21 | No numeric table | | Netlists only |
| filters `lowpass`, mesa `mesgout`, `res_partition` | AC format changed | | Regenerate |

Compact model QA references (`tests/<model>/{nmos,pmos}/reference/*.standard`, plain columns of numbers, bias defined in `qaSpec`):

| Suite | Tests per polarity | qaSpec / simulated version | Tests with > 1 % error (n, p) | Worst | Use |
|---|---|---|---|---|---|
| bsim3 | 14 | 3.3.0 / 3.3.0 | 3, 0 | 3.2 % | Good, tolerance about 5 % on n |
| bsim4 | 33 | 4.5.0 / 4.8.1 | 0, 1 | 1.1 % | Good, best first target |
| bsimsoi | 10 | 4.4 / 4.4 | 0, 2 | 1.05 % | Good |
| hisim | 60 | 2.7.0 / 2.8.0 | 26, 52 | 97 % | References are for an older version; regenerate |
| hisimhv1 | 50 | 1.2.4 / 1.2.4 | 1, 2 | 17 % (substrate current) | Good |
| hisimhv2 | 53 | 2.1.0 / 2.20 | 14, 16 | 96 % | Version mismatch; mostly AC. Regenerate |

220 bias tests per polarity in total; DC, AC versus bias, AC versus frequency and noise, several temperatures. This format is simple to read from Rust and is the best oracle in the tree.

Regression tests use `.control` scripts that check their own results and print a pass message. They are valuable for parser and front end behaviour (`lib-processing`, `subckt-processing`, `temper`, `model/binning`, `sens`, `pz`) but need the control language. XSPICE has only 5 tests (`d_ram`, `d_source`, `d_state`, `switch-ac`, `codemodel-after-circuit`), so 81 models are almost untested; new references are needed.

License of tests: Modified BSD by the general rule in COPYING ("adopted for all of its source code, test and example files"). `tests/bin/*.pl` (Colin McAndrew's QA programs) carry no separate licence text. SOI netlists come from the Berkeley BSIM packages (`DEVICES:751,766,781`), so keep the attribution.

### 8.3 Suggested reference strategy

1. Commit a pinned ngspice build recipe (commit `69fd6d47`) and a generator that writes references as binary or CSV with metadata: version, options, tolerances. ngspice is then a development-time tool only, never a runtime dependency.
2. Compare per quantity with absolute and relative tolerance; interpolate transients to a common grid; never compare text.
3. For each model run operating point sweeps over geometry, temperature and polarity, compare currents, charges, conductances and capacitances, and check AD derivatives with finite differences.
4. Use `tests/bsim4`, `bsim3`, `bsimsoi`, `hisimhv1` as they are; regenerate the others.
5. Add analytic tests (charge conservation, symmetry, zero current at zero bias, reciprocity, noise of a resistor) that do not depend on ngspice.

## 9. Demand and effort order

| Step | Content | Can run in parallel with |
|---|---|---|
| 1 | Device trait, AD numbers, limiting, parameter macro, comparator; R C L K V I E F G H; D and MOS1 as pilot nonlinear devices | - |
| 2a | B source and expressions; switches; T; BJT; JFET; MOS3; VDMOS | 2b, 2c, 2d |
| 2b | BSIM4 4.8.3, then 4.7-4.5; BSIM3 3.3 and 3.2.4 | all of step 2 |
| 2c | OSDI host with Rust dummy modules, `osdi_bind` | all of step 2 |
| 2d | Event engine crate, digital type, gates, bridges, auto-bridge | all of step 2 |
| 3 | Remaining code models, U devices, `d_cosim`, table models (clean room), TLINE family, LTRA, nport, VBIC, MOS2/6/9, JFET2, MES | each item is independent |
| 4 | Legacy tier: MESA, HFET, BSIM1/2, BSIM3 3.0/3.1, TXL, CPL, URC, SOI PD/FD/DD if wanted | |
| 5 | CIDER 1-D, then 2-D | |

## 10. Not verified

- XSPICE code models, `d_cosim`, Verilator, Icarus and GHDL shims were read, not run.
- No real `.osdi` model was loaded; only the dummy modules from the ngspice tests.
- Availability, version and licence of upstream Verilog-A sources; licence and version of OpenVAF.
- Demand ratings are judgement; there is no usage data in the tree.
- "Internal unknowns" is a count of possible node creations, not measured per configuration.

Work files next to this document: `gen.py` and `cm.py` produced the tables, `cmp.py` the numeric comparison; `target-ngspice-devices/` keeps the build logs, QA logs (`cmc/`), `ctest.log` and the ngspice binary (no XSPICE). The source copy was deleted.
