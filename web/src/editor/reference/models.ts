/**
 * The model types with their parameters. `tests/wasm/reference.test.ts` checks
 * that the simulator accepts every name here.
 */

export interface ParameterReference {
  name: string;
  /** Other spellings that the simulator reads. */
  aliases: string[];
  /** As text, or empty when it is optional without a default. */
  initial: string;
  summary: string;
}

export interface ModelReference {
  types: string[];
  /** The values of `level` that select it, when the types have another model without them. */
  levels?: string[];
  title: string;
  parameters: ParameterReference[];
}

/** Lines of `name,alias default meaning`; `-` stands for no default. */
function read(text: string): ParameterReference[] {
  const lines = text.trim().split("\n");
  return lines.map((line) => {
    const [names = "", initial = "", ...summary] = line.trim().split(/\s+/);
    const [name = "", ...aliases] = names.split(",");
    return { name, aliases, initial: initial === "-" ? "" : initial, summary: summary.join(" ") };
  });
}

/** Lines of `name meaning` for the times of a digital device, each with a
 * minimum, a typical and a largest value. */
function times(text: string): ParameterReference[] {
  const values = [["mn", "at least"], ["ty", "typical"], ["mx", "at most"]];
  return text
    .trim()
    .split("\n")
    .flatMap((line) => {
      const [name = "", ...summary] = line.trim().split(/\s+/);
      return values.map(([ending, value]) => ({
        name: `${name}${ending}`,
        aliases: [],
        initial: "",
        summary: `${summary.join(" ")}, ${value}`,
      }));
    });
}

/** The states of a `dinput` or `doutput` model that are listed. There can be 20. */
const STATES = 6;

/** The lines once for each number, which replaces the `-` in a name or follows it. */
function numbered(count: number, text: string, first = 0): string {
  const lines = text.trim().split("\n");
  const numbers = Array.from({ length: count }, (_, at) => at + first);
  return numbers
    .flatMap((number) => lines.map((line) => line.trim().replace(/^([a-z]+)-?([a-z]*)/, `$1${number}$2`)))
    .join("\n");
}

const SUBSTRATE = `
  w 1m Width in metres
  h 1m Height of the substrate in metres
  er 9.8 Permittivity of the substrate
  t 35u Thickness of the metal in metres
  rho 0.022u Resistivity of the metal in ohm metres
  d 0.15u Roughness of the metal in metres
  tand 0.2m Loss tangent of the substrate
`.trim();
const GATE_TIMES = `
  tplh Delay from low to high
  tphl Delay from high to low
`;
const ADDRESS_TIMES = `
  tpadh Delay from the address to an output that goes high
  tpadl Delay from the address to an output that goes low
`;
const PRESET_TIMES = `
  tppcqlh Delay from preset or clear to an output that goes high
  tppcqhl Delay from preset or clear to an output that goes low
  twpcl Shortest preset or clear pulse, which is not checked
`;

const DIODE = read(`
  is,js 1e-14 Saturation current in amperes
  n 1 Emission coefficient
  rs 0 Series resistance in ohms
  cjo,cj0,cj 0 Junction capacitance at zero bias
  vj,pb 1 Junction potential in volts
  m,mj 0.5 Grading coefficient
  tt 0 Transit time in seconds
  bv,vb,vrb,var - Breakdown voltage
  ibv,ib 1m Current at the breakdown voltage
  nbv,nz - Emission coefficient in breakdown, as n
  fc 0.5 Where the forward capacitance becomes a line
  eg 1.11 Energy gap in electronvolts
  xti 3 Temperature exponent of is
  isr 0 Recombination current
  nr 2 Emission coefficient of recombination
  ikf,ik 0 Knee of high forward current
  ikr 0 Knee of high reverse current
  jsw,isw 0 Saturation current of the sidewall
  ns - Emission coefficient of the sidewall, as n
  cjp,cjsw 0 Capacitance of the sidewall
  php,vjsw 1 Potential of the sidewall
  mjsw 0.33 Grading coefficient of the sidewall
  area 1 Area factor
  pj 0 Perimeter factor
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  trs,trs1 0 Temperature coefficient of rs
  trs2 0 Quadratic temperature coefficient of rs
  tcv,tbv1 0 Temperature coefficient of bv
  tbv2 0 Quadratic temperature coefficient of bv
  tikf 0 Temperature coefficient of ikf
  ibvl 0 Current at bv of a slower rise before the breakdown
  nbvl 1 Emission coefficient of that rise
  jtun 0 Tunnelling current
  ntun 30 Emission coefficient of tunnelling
  tnom,tref - Temperature at which the parameters hold
  level 1 1 or 3; at level 3 the w and l of the element give area and perimeter
`);

const BIPOLAR = read(`
  is 1e-16 Transport saturation current
  bf 100 Forward current gain
  nf 1 Forward emission coefficient
  vaf,va 0 Forward Early voltage; 0 means none
  ikf,ik 0 Knee of high forward current; 0 means none
  ise,c2 0 Base-emitter leakage current
  ne 1.5 Emission coefficient of ise
  br 1 Reverse current gain
  nr 1 Reverse emission coefficient
  var,vb 0 Reverse Early voltage; 0 means none
  ikr 0 Knee of high reverse current; 0 means none
  isc,c4 0 Base-collector leakage current
  nc 2 Emission coefficient of isc
  rb 0 Base resistance
  rbm - Base resistance at high current, as rb
  irb 0 Current at which the base resistance is halfway
  re 0 Emitter resistance
  rc 0 Collector resistance
  rco 0 Resistance of the epitaxial collector, for quasi-saturation; 0 means none
  vo 10 Voltage at which the current through rco saturates
  gamma 1e-11 Doping of the epitaxial collector
  qco 0 Charge of the epitaxial collector
  quasimod 0 1 lets rco, vo and gamma follow the temperature
  vg 1.206 Band gap for gamma with quasimod=1
  cn 2.42 Temperature exponent of rco with quasimod=1; 2.2 for pnp
  d 0.87 Temperature exponent of the drift velocity with quasimod=1; 0.52 for pnp
  cje 0 Base-emitter capacitance
  vje,pe 0.75 Base-emitter potential
  mje,me 0.33 Base-emitter grading coefficient
  cjc 0 Base-collector capacitance
  vjc,pc 0.75 Base-collector potential
  mjc,mc 0.33 Base-collector grading coefficient
  xcjc 1 Part of cjc at the internal base
  cjs,csub,ccs 0 Substrate capacitance
  vjs,ps 0.75 Substrate potential
  mjs,ms 0 Substrate grading coefficient
  tf 0 Forward transit time
  xtf 0 How tf depends on bias
  vtf 0 Voltage at which tf changes
  itf 0 Current at which tf changes
  ptf 0 Excess phase in degrees
  tr 0 Reverse transit time
  fc 0.5 Where the forward capacitance becomes a line
  eg 1.11 Energy gap in electronvolts
  xti 3 Temperature exponent of is
  xtb 0 Temperature exponent of the gains
  nkf,nk 0.5 Exponent of the high current knee
  iss 0 Substrate saturation current
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  tnom,tref - Temperature at which the parameters hold
  level 1 Only 1
  level 1 1; 4 or 9 is VBIC, which has other parameters
`);

const VBIC = read(`
  level 1 4 or 9 for this model
  is 1e-16 Transport saturation current
  nf 1 Forward emission coefficient
  nr 1 Reverse emission coefficient
  isrr 1 Ratio of the reverse to the forward transport saturation current
  ibei 1e-18 Ideal base-emitter saturation current
  nei 1 Emission coefficient of ibei
  iben 0 Non-ideal base-emitter saturation current
  nen 2 Emission coefficient of iben
  wbe 1 Share of the base-emitter junction at the inner base
  ibci 1e-16 Ideal base-collector saturation current
  nci 1 Emission coefficient of ibci
  ibcn 0 Non-ideal base-collector saturation current
  ncn 2 Emission coefficient of ibcn
  vef 0 Forward Early voltage; 0 means none
  ver 0 Reverse Early voltage; 0 means none
  ikf 0 Knee of high forward current; 0 means none
  ikr 0 Knee of high reverse current; 0 means none
  nkf 0.5 Exponent of the high current knee
  qbm 0 Base charge: 0 as in VBIC, 1 as in Gummel-Poon
  rcx 0 Outer collector resistance
  rci 0 Epitaxial collector resistance
  vo,v0 0 Voltage at which the drift in the collector saturates; 0 means never
  gamm 0 Doping of the epitaxial collector
  hrcf 1 Factor of the epitaxial current at high voltages
  qco,qc0 0 Charge of the epitaxial collector
  rbx 0 Outer base resistance
  rbi 0 Inner base resistance
  re 0 Emitter resistance
  rs 0 Substrate resistance
  rbp 0 Base resistance of the parasitic transistor
  isp 0 Transport saturation current of the parasitic transistor
  wsp 1 Share of isp that the outer base controls
  nfp 1 Emission coefficient of isp
  ibeip 0 Ideal parasitic base-emitter saturation current
  ibenp 0 Non-ideal parasitic base-emitter saturation current
  ibcip 0 Ideal parasitic base-collector saturation current
  ncip 1 Emission coefficient of ibcip
  ibcnp 0 Non-ideal parasitic base-collector saturation current
  ncnp 2 Emission coefficient of ibcnp
  ikp 0 Knee of high parasitic current; 0 means none
  avc1 0 First avalanche parameter, in 1/V; 0 means no avalanche
  avc2 0 Second avalanche parameter
  vbbe 0 Breakdown voltage of the base-emitter junction; 0 means none
  nbbe 1 Emission coefficient of that breakdown
  ibbe 1u Current at vbbe
  cje 0 Base-emitter capacitance
  pe 0.75 Base-emitter potential
  me 0.33 Base-emitter grading coefficient
  aje -0.5 Smoothness of the base-emitter capacitance; a line above fc unless positive
  cjc 0 Base-collector capacitance
  pc 0.75 Base-collector potential
  mc 0.33 Base-collector grading coefficient
  ajc -0.5 Smoothness of the base-collector capacitance
  cjep 0 Outer base-collector capacitance
  cjcp 0 Substrate capacitance
  ps 0.75 Substrate potential
  ms 0.33 Substrate grading coefficient
  ajs -0.5 Smoothness of the substrate capacitance
  fc 0.9 Where the forward capacitance bends
  cbeo,cbe0 0 Fixed base-emitter capacitance
  cbco,cbc0 0 Fixed base-collector capacitance
  ccso 0 Fixed collector-substrate capacitance
  tf 0 Forward transit time
  qtf 0 How tf depends on the width of the base
  xtf 0 How tf depends on bias
  vtf 0 Voltage at which tf changes; 0 means none
  itf 0 Current at which tf changes
  tr 0 Reverse transit time
  td 0 Delay of the forward current, for excess phase
  rth 0 Thermal resistance in K/W; it needs the fifth node
  cth 0 Thermal capacitance in J/K
  selft 1 0 turns off self-heating
  kfn 0 Flicker noise coefficient
  afn 1 Flicker noise exponent of the current
  bfn 1 Flicker noise exponent of the frequency
  tnom,tref - Temperature at which the parameters hold
  dtemp 0 Kelvin above the temperature of the circuit
  ea 1.12 Activation energy of is in electronvolts
  eap 1.12 Activation energy of isp
  eaie 1.12 Activation energy of ibei
  eaic 1.12 Activation energy of ibci and ibeip
  eais 1.12 Activation energy of ibcip
  eane 1.12 Activation energy of iben
  eanc 1.12 Activation energy of ibcn and ibenp
  eans 1.12 Activation energy of ibcnp
  dear 0 Activation energy of isrr
  xis 3 Temperature exponent of is
  xii 3 Temperature exponent of the ideal base currents
  xin 3 Temperature exponent of the non-ideal base currents
  xisr 0 Temperature exponent of isrr
  xikf 0 Temperature exponent of ikf
  xvo,xv0 0 Temperature exponent of vo
  xrcx,xrc 0 Temperature exponent of rcx
  xrci 0 Temperature exponent of rci
  xrbx,xrb 0 Temperature exponent of rbx
  xrbi 0 Temperature exponent of rbi
  xre 0 Temperature exponent of re
  xrs 0 Temperature exponent of rs
  xrbp 0 Temperature exponent of rbp
  tnf 0 Temperature coefficient of nf and nr
  tavc 0 Temperature coefficient of avc2
  tvbbe1 0 Linear temperature coefficient of vbbe
  tvbbe2 0 Quadratic temperature coefficient of vbbe
  tnbbe 0 Temperature coefficient of nbbe
`);

const JFET = read(`
  vto,vt0 -2 Threshold voltage
  beta 1e-4 Transconductance factor in A/V²
  lambda 0 Channel length modulation in 1/V
  rd 0 Drain resistance
  rs 0 Source resistance
  cgs 0 Gate-source capacitance
  cgd 0 Gate-drain capacitance
  pb 1 Gate junction potential
  is 1e-14 Gate saturation current
  n 1 Gate emission coefficient
  b 1 Doping tail parameter
  fc 0.5 Where the forward capacitance becomes a line
  eg 1.11 Energy gap in electronvolts
  xti 0 Temperature exponent of is
  bex 0 Temperature exponent of beta
  tcv 0 Temperature coefficient of vto
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  tnom - Temperature at which the parameters hold
  level 1 1; 2 is the model of Parker and Skellern, which has other parameters
`);

const PARKER = read(`
  level 1 2 for this model
  vto,vt0 -2 Threshold voltage
  beta 1e-4 Transconductance factor
  lambda 0 Channel length modulation in 1/V
  q 2 Power law of the saturated current, at least 1
  p 2 Power law of the resistive region
  vst 0 Width of the exponential region below threshold; 0 means none
  mvst 0 How vst grows with the drain voltage, in 1/V
  xi 1000 Saturation voltage factor
  mxi 0 How the saturation voltage changes with the gate voltage
  z 1 How gradually the current saturates
  lfgam 0 Feedback of the drain when it changes slowly
  lfg1 0 How the gate voltage changes lfgam
  lfg2 0 How the drain voltage changes lfgam
  hfgam - Feedback of the drain for fast changes; as lfgam if not given
  hfg1 0 How the gate voltage changes hfgam
  hfg2 0 How the drain voltage changes hfgam
  hfeta 0 Feedback of the gate for fast changes
  hfe1 0 How the drain voltage changes hfeta
  hfe2 0 How the gate voltage changes hfeta
  taug 0 Relaxation time of the feedback
  delta 0 Loss of current by the power, in 1/W
  taud 0 Relaxation time of that loss
  vbi,pb 1 Gate junction potential
  is 1e-14 Gate saturation current
  n 1 Gate emission coefficient
  ibd 0 Breakdown current of the gate
  vbd 1 Breakdown potential of the gate
  cgs 0 Gate-source capacitance
  cgd 0 Gate-drain capacitance
  cds 0 Drain-source capacitance
  acgam 0 How the drain voltage moves the gate charge
  xc 0 Share of the gate capacitance left after pinch-off
  fc 0.5 Where the forward capacitance becomes a line
  rd 0 Drain resistance
  rs 0 Source resistance
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  tnom - Temperature at which the parameters hold
`);

const MESFET = read(`
  vto,vt0 -2 Threshold voltage; the same sign for both types
  beta 2.5e-3 Transconductance factor in A/V²
  b 0.3 Loss of transconductance at a high gate voltage in 1/V
  alpha 2 Steepness below saturation in 1/V
  lambda 0 Channel length modulation in 1/V
  rd 0 Drain resistance
  rs 0 Source resistance
  cgs 0 Gate-source capacitance
  cgd 0 Gate-drain capacitance
  pb 1 Gate junction potential, above 0.5 V
  is 1e-14 Gate saturation current
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  level 1 Only 1
`);

const GASFET = read(`
  level 1 1 is Curtice, 2 Statz, 3 TOM, 4 Parker and Skellern, 5 TOM-2
  vto -2.5 Threshold voltage
  beta 0.1 Transconductance factor
  alpha 2 Steepness below saturation in 1/V, not at level 4
  lambda 0 Channel length modulation in 1/V, at levels 1, 2 and 4
  b 0.3 Loss of transconductance at a high gate voltage in 1/V, at level 2
  q 2 Power law of the current, at least 1, from level 3
  gamma 0 How the drain voltage lowers the threshold, at levels 3 and 5
  delta 0 Loss of current by the power in 1/W, from level 3
  dvt 0 Shift of the threshold, at levels 3 and 5
  dvtt 0 Another shift of the threshold, at levels 3 and 5
  btrk 0 How beta follows these shifts, at levels 3 and 5
  ng 0 Width of the region below threshold in units of kT/q, at level 5
  nd 0 How ng grows with the drain voltage, at level 5
  tau 0 Delay of the channel current, not at level 4
  m 0.5 Grading of the gate junctions, at levels 1 to 3
  vdelta 0.2 Volts over which the gate charge vanishes, at levels 2, 3 and 5
  vmax 0.5 Voltage above which the gate capacitance stays constant, below vbi
  vbi 1 Gate junction potential
  is 1e-14 Gate saturation current
  n 1 Gate emission coefficient
  cgs 0 Gate-source capacitance
  cgd 0 Gate-drain capacitance
  cds 0 Drain-source capacitance
  fc 0.5 Where the forward capacitance becomes a line, at levels 1 and 4
  rd 0 Drain resistance
  rs 0 Source resistance
  rg 0 Gate resistance
  eg 1.11 Energy gap in electronvolts
  xti 0 Temperature exponent of is
  vtotc 0 Temperature coefficient of vto in volts per degree
  betatce 0 Temperature coefficient of beta in percent per degree
  trd1 0 Temperature coefficient of rd
  trs1 0 Temperature coefficient of rs
  trg1 0 Temperature coefficient of rg
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  tnom - Temperature at which the parameters hold
  alphatce 0 Temperature coefficient of alpha in percent per degree, at level 5
  gammatc 0 Temperature coefficient of gamma, at level 5
  vbitc 0 Temperature coefficient of vbi, at level 5
  cgstce 0 Temperature coefficient of cgs, at level 5
  cgdtce 0 Temperature coefficient of cgd, at level 5
`);

const GASFET_PARKER = read(`
  level 1 4 for this model
  vto -2.5 Threshold voltage
  beta 0.1 Transconductance factor
  lambda 0 Channel length modulation in 1/V
  q 2 Power law of the saturated current, at least 1
  p 2 Power law of the resistive region
  vst 0 Width of the exponential region below threshold; 0 means none
  mvst 0 How vst grows with the drain voltage, in 1/V
  xi 1000 Saturation voltage factor
  mxi 0 How the saturation voltage changes with the gate voltage
  z 0.5 How gradually the current saturates
  lfgam 0 Feedback of the drain when it changes slowly
  lfg1 0 How the gate voltage changes lfgam
  lfg2 0 How the drain voltage changes lfgam; the sign is not that of njf
  hfgam 0 Feedback of the drain for fast changes
  hfg1 0 How the gate voltage changes hfgam
  hfg2 0 How the drain voltage changes hfgam; the sign is not that of njf
  hfeta 0 Feedback of the gate for fast changes
  hfe1 0 How the drain voltage changes hfeta; the sign is not that of njf
  hfe2 0 How the gate voltage changes hfeta
  taug 0 Relaxation time of the feedback
  delta 0 Loss of current by the power, in 1/W
  taud 0 Relaxation time of that loss
  ibd 0 Breakdown current of the gate
  vbd 1 Breakdown potential of the gate
  acgam 0 How the drain voltage moves the gate charge
  xc 0 Share of the gate capacitance left after pinch-off
  vbi 1 Gate junction potential
  is 1e-14 Gate saturation current
  n 1 Gate emission coefficient
  cgs 0 Gate-source capacitance
  cgd 0 Gate-drain capacitance
  cds 0 Drain-source capacitance
  fc 0.5 Where the forward capacitance becomes a line, at levels 1 and 4
  rd 0 Drain resistance
  rs 0 Source resistance
  rg 0 Gate resistance
  eg 1.11 Energy gap in electronvolts
  xti 0 Temperature exponent of is
  vtotc 0 Temperature coefficient of vto in volts per degree
  betatce 0 Temperature coefficient of beta in percent per degree
  trd1 0 Temperature coefficient of rd
  trs1 0 Temperature coefficient of rs
  trg1 0 Temperature coefficient of rg
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  tnom - Temperature at which the parameters hold
`);

const IGBT = read(`
  area 1e-5 Area of the device in square metres
  agd 5e-6 Area below the gate in square metres, less than area
  wb 9e-5 Width of the base in metres
  nb 2e14 Doping of the base per cubic centimetre
  tau 7.1e-6 Lifetime of the carriers in the base
  kp 0.38 Transconductance of the MOSFET in A/V²
  kf 1 Factor on the drain voltage below saturation
  theta 0.02 Loss of transconductance with gate drive in 1/V
  vt 4.7 Threshold voltage
  vtd 1e-3 Voltage at which the region below the gate depletes
  cgs 1.24e-8 Gate-emitter capacitance in farads per square centimetre
  coxd 3.5e-8 Oxide capacitance below the gate in farads per square centimetre
  jsne 6.5e-13 Saturation current density of the emitter in amperes per square centimetre
  mun 1500 Mobility of electrons in cm²/Vs
  mup 450 Mobility of holes in cm²/Vs
  bvf 1 Factor on the breakdown voltage
  bvn 4 Exponent of the avalanche multiplication
  kfn 0 Flicker noise coefficient
  afn 1 Flicker noise exponent
  tnom - Temperature at which the parameters hold
`);

const MOSFET = read(`
  vto,vt0 - Threshold voltage
  kp 2e-5 Transconductance factor in A/V²
  gamma - Body effect in square root of V
  phi - Surface potential in volts
  lambda 0 Channel length modulation in 1/V, at levels 1 and 2
  tox - Oxide thickness in metres; at level 1, gates have no capacitance without it
  uo,u0 600 Mobility in cm²/Vs
  nsub - Substrate doping per cm³
  nss 0 Surface states per cm²
  tpg 1 Gate material: 1, 0 or -1
  ld 0 Lateral diffusion in metres
  wd 0 Lateral diffusion at each side of the width
  rd - Drain resistance
  rs - Source resistance
  rsh - Sheet resistance of drain and source
  rg 0 Gate resistance
  rb 0 Bulk resistance
  rds 0 Resistance beside the channel; 0 means none
  delta 0 Levels 2 and 3: threshold of narrow channels
  xj 0 Levels 2 and 3: depth of drain and source in metres
  nfs 0 Levels 2 and 3: fast surface states per cm², for the current below threshold
  vmax 0 Levels 2 and 3: highest drift velocity in m/s; 0 means no limit
  ucrit 1e4 Level 2: field in V/cm above which the mobility falls
  uexp 0 Level 2: exponent of that loss
  neff 1 Level 2: factor on the doping at the end of the channel
  theta 0 Level 3: loss of mobility with gate voltage in 1/V
  eta 0 Level 3: loss of threshold with drain voltage
  kappa 0.2 Level 3: shortening of the channel in saturation
  xl 0 Level 3: added to the length in metres
  xw 0 Level 3: added to the width in metres
  delvto,delvt0 0 Level 3: added to the threshold
  is 1e-14 Bulk junction saturation current
  js 0 Bulk junction current per m²
  cbd - Bulk-drain capacitance
  cbs - Bulk-source capacitance
  cj 0 Bulk junction capacitance per m²
  mj 0.5 Grading coefficient of cj
  cjsw 0 Sidewall capacitance per metre
  mjsw 0.5 Grading coefficient of cjsw; 0.33 at levels 2 and 3
  pb 0.8 Bulk junction potential
  pbsw - Potential of the sidewall; pb by default
  jssw 0 Sidewall junction current per metre
  n 1 Emission coefficient of the bulk junctions
  tt 0 Transit time of the bulk junctions
  cgso 0 Gate-source overlap capacitance per metre
  cgdo 0 Gate-drain overlap capacitance per metre
  cgbo 0 Gate-bulk overlap capacitance per metre
  fc 0.5 Where the forward capacitance becomes a line
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  nlev 2 Which noise equations hold, 0 to 3
  tnom - Temperature at which the parameters hold
  level 1 Shichman-Hodges, 2 geometry-based, 3 or 9 semi-empirical, 6 Sakurai-Newton; 8 or 49 is BSIM3, 14 or 54 is BSIM4, 68 is HiSIM2, 73 is HiSIM_HV; their other parameters are not listed here
  version - Version of the BSIM equations, such as 3.3 or 4.8
`);

const POWER_LAW = read(`
  level 1 6 for this model
  vto,vt0 - Threshold voltage
  kc 5e-5 Saturation current of a square channel at 1 V above the threshold; from uo and tox if there is a tox
  nc 1 Exponent of the saturation current
  kv 2 Saturation voltage at 1 V above the threshold
  nv 0.5 Exponent of the saturation voltage
  gamma - Body effect in square root of V
  phi - Surface potential in volts
  gamma1 0 Threshold per volt between source and bulk
  sigma 0 Loss of threshold per volt of the drain
  lambda 0 Slope of the current with the drain voltage in 1/V
  lambda0 - The same; it counts before lambda
  lambda1 0 Added to that slope per volt between source and bulk
  tox - Oxide thickness in metres; gates have no capacitance without it
  uo,u0 600 Mobility in cm²/Vs
  nsub - Substrate doping per cm³
  nss 0 Surface states per cm²
  tpg 1 Gate material: 1, 0 or -1
  ld 0 Lateral diffusion in metres
  wd 0 Lateral diffusion at each side of the width
  rd - Drain resistance
  rs - Source resistance
  rsh - Sheet resistance of drain and source
  rg 0 Gate resistance
  rb 0 Bulk resistance
  rds 0 Resistance beside the channel; 0 means none
  is 1e-14 Bulk junction saturation current
  js 0 Bulk junction current per m²
  jssw 0 Sidewall junction current per metre
  n 1 Emission coefficient of the bulk junctions
  tt 0 Transit time of the bulk junctions
  cbd - Bulk-drain capacitance
  cbs - Bulk-source capacitance
  cj 0 Bulk junction capacitance per m²
  mj 0.5 Grading coefficient of cj
  cjsw 0 Sidewall capacitance per metre
  mjsw 0.5 Grading coefficient of cjsw
  pb 0.8 Bulk junction potential
  pbsw - Potential of the sidewall; pb by default
  cgso 0 Gate-source overlap capacitance per metre
  cgdo 0 Gate-drain overlap capacitance per metre
  cgbo 0 Gate-bulk overlap capacitance per metre
  fc 0.5 Where the forward capacitance becomes a line
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  nlev 2 Which flicker noise equation holds, 0 to 2
  tnom - Temperature at which the parameters hold
`);

const POWER_MOSFET = read(`
  vto,vth0 3 Threshold voltage; -3 for the p-channel type
  kp 20 Transconductance in A/V²; 10 for the p-channel type
  lambda 0 Channel length modulation in 1/V
  theta 0 Loss of mobility with gate voltage in 1/V
  mtriode 1 Factor on the drain voltage below saturation
  ksubthres 0.1 Gate voltage per factor e in weak inversion
  subshift 0 Shift of the threshold of weak inversion
  rd 0 Drain resistance
  rs 0 Source resistance
  rg 0 Gate resistance
  rb 0 Resistance of the body diode
  rds 0 Resistance between drain and source; 0 means none
  rq 0 Quasi-saturation: resistance added to rd; it needs vq and rd
  vq 0 Quasi-saturation: drain voltage at half of rq
  cgs 1.4n Gate-source capacitance
  cgdmax 2n Largest gate-drain capacitance
  cgdmin 20p Smallest gate-drain capacitance
  a 1 Steepness between cgdmin and cgdmax
  is 1e-14 Saturation current of the body diode
  n 1 Emission coefficient of the body diode
  eg - Band gap in eV
  xti - Temperature exponent of is
  bv - Breakdown voltage; none by default
  ibv 1e-10 Current at bv
  nbv - Emission coefficient of the breakdown
  cjo 0.5n Capacitance of the body diode without a voltage
  vj 0.8 Junction potential
  m 0.5 Grading coefficient
  fc 0.5 Where the forward capacitance becomes a line
  tt 0 Transit time of the body diode
  vp 0 Soft recovery: share of tt by which the stored charge lags
  tcvth,vtotc 0 Change of the threshold per kelvin
  mu,bex -1.5 Temperature exponent of kp
  texp0 - Temperature exponent of rd, in place of trd1 and trd2
  texp1 0.3 Temperature exponent of rq
  trd1 0 Linear temperature coefficient of rd
  trd2 0 Quadratic temperature coefficient of rd
  trs1 0 Linear temperature coefficient of rs
  trs2 0 Quadratic temperature coefficient of rs
  trg1 0 Linear temperature coefficient of rg
  trg2 0 Quadratic temperature coefficient of rg
  trb1 0 Linear temperature coefficient of rb
  trb2 0 Quadratic temperature coefficient of rb
  tksubthres1 0 Linear temperature coefficient of ksubthres
  tksubthres2 0 Quadratic temperature coefficient of ksubthres
  rthjc 1 Thermal resistance from junction to case in K/W
  rthca 23 Thermal resistance from case to ambient in K/W
  cthj 10u Thermal capacitance in J/K
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  tnom - Temperature at which the parameters hold
`);

/** The MESFETs of Shur and others: what all three levels have. */
const UNIFIED = `
  level 1 Equations: 2 uniform doping, 3 delta doping, 4 a sheet of charge
  vto,vt0 -1.26 Threshold voltage
  lambda 0.045 Output conductance
  lambdahf 0.045 The same for fast signals, with flo and delfo
  flo 0 Frequency around which lambda changes to lambdahf
  delfo 0 Width of that change; 0 leaves it out
  tf - Temperature of the traps that shift flo and delfo
  eta 1.73 Subthreshold ideality factor
  m 2.5 Shape of the knee, at least 1
  mc 3 The same for the capacitances
  sigma0 0.081 Lowering of the threshold by the drain
  vsigmat 1.01 Gate drive at which that lowering ends
  vsigma 0.1 Width of that end
  mu 0.23 Mobility in m2/Vs
  mu1 0 First part of the mobility at high temperatures
  mu2 0 Second part
  xtm0 0 Exponent of the temperature for mu
  xtm1 0 The same for mu1
  xtm2 0 The same for mu2
  tmu 27 Temperature at which the mobilities hold
  delta 5 Width of the transition at the threshold
  rd 0 Drain resistance
  rs 0 Source resistance
  rg 0 Gate resistance
  ri 0 In series with the capacitance to the source
  rf 0 In series with the capacitance to the drain
  rdi 0 Inner drain resistance, within the current equation
  rsi 0 Inner source resistance
  phib 0.5 Barrier of the gate in eV
  tphib,phib1 0 Its temperature coefficient
  astar 40k Richardson constant in A/(m K)2
  n 1 Emission coefficient of the gate
  ggr 40 Reverse conductance of the gate per area
  del 0.04 Dependence of that conductance on the voltage
  tggr,xchi 0.033 Its temperature coefficient
  tvto,alphat 0 Temperature coefficient of vto
  tlambda - Temperature in degrees at which lambda has fallen to zero
  teta0 - Temperature coefficient of eta, as a temperature
  teta1 - The same for a part that falls with the temperature
  rtc1 0 Linear temperature coefficient of the resistances
  rtc2 0 Quadratic temperature coefficient
  ks 0 Effect of a gate beside the transistor
  vsg 0 Voltage of that gate
  ag 0 Part of the drain junction in the gate current`;
/** Levels 2 and 3 have these, too. */
const COMPRESSED = `
  theta 0 Growth of the mobility with the gate voltage
  alpha 0 Change of the knee with the gate voltage
  tc 0 Transconductance compression
  zeta 1 Shape of that compression`;
const MESFET_UNIFORM = read(`${UNIFIED}${COMPRESSED}
  d 120n Depth of the channel
  nd 2e23 Doping per cubic metre
  vs 150k Saturation velocity in m/s
`);
const MESFET_DELTA = read(`${UNIFIED}${COMPRESSED}
  du 35n Depth of the lightly doped layer
  ndu 1e22 Its doping per cubic metre
  th 10n Thickness of the delta-doped layer
  ndelta 6e24 Its doping per cubic metre
  beta 8.5m Transconductance parameter
`);
const MESFET_SHEET = read(`${UNIFIED}
  d 120n Depth of the channel
  vs 150k Saturation velocity in m/s
  nmax 2e16 Most electrons per square metre
  gamma 3 Shape of the approach to nmax
  epsi 108.4p Permittivity in F/m
  cas 1 Factor on the capacitance above the threshold
  cbs 1 Factor on the capacitance below it
`);

/** The HFETs of the same authors. */
const HETERO = `
  level 5 Equations: 5 the full model, 6 with a simple gate
  vt0,vto 0.15 Threshold voltage; -0.15 for phfet
  lambda 0.15 Output conductance
  eta 1.28 Subthreshold ideality factor; 1.4 for phfet
  m 3 Shape of the knee, at least 1
  mc 3 The same for the capacitances
  p 1 Shares of the capacitances in saturation
  gamma 3 Shape of the approach to nmax
  nmax 2e16 Most electrons per square metre
  sigma0 57m Lowering of the threshold by the drain
  vsigmat 0.3 Gate drive at which that lowering ends
  vsigma 0.1 Width of that end
  mu 0.4 Mobility in m2/Vs; 0.03 for phfet
  vs 150k Saturation velocity in m/s; 80k for phfet
  di 40n Distance from the gate to the channel
  deltad 4.5n Correction to it for the width of the well
  delta 3 Width of the transition at the threshold
  epsi 108.4p Permittivity in F/m
  vt1 - Threshold of the charge in the barrier; from nmax without it
  d1 30n Distance from the gate to that charge
  eta1 2 Its ideality factor
  vt2 - Threshold of a second channel; vt0 without it
  d2 - Distance from the gate to the second channel, which needs eta2, too
  eta2 - Its ideality factor
  rd 0 Drain resistance
  rs 0 Source resistance
  rdi 0 Inner drain resistance, within the current equation
  rsi 0 Inner source resistance
  del 0.04 Dependence of ggr on the voltage
  kvto 0 Fall of the threshold per degree
  kmu 0 Fall of the mobility per degree
  klambda 0 Growth of lambda per degree`;
const HFET_FULL = read(`${HETERO}
  ggr 40 Reverse conductance of the gate per area
  rg 0 Gate resistance
  ri 0 In series with the capacitance to the source
  rf 0 In series with the capacitance to the drain
  cds 0 Capacitance from drain to source
  fgds 0 Frequency around which the output conductance changes
  delf 0 Width of that change; 0 leaves it out
  tf - Temperature of the traps that shift fgds and delf
  kappa 0 What fast signals add to the output conductance
  gatemod 0 Gate current: 0 two diodes in series, 1 with hot electrons
  js1s 1 Current density of the first diode at the source, in A/m2
  js1d 1 The same at the drain
  js2s 1.15meg Current density of the second diode at the source
  js2d 1.15meg The same at the drain
  m1s 1.32 Ideality factor of the first diode at the source
  m1d 1.32 The same at the drain
  m2s 6.9 Ideality factor of the second diode at the source
  m2d 6.9 The same at the drain
  rgs 90 Resistance of the gate current to the source
  rgd 90 The same to the drain
  phib 0.5 Barrier in eV, with gatemod=1 like all below
  astar 40k Richardson constant in A/(m K)2
  talpha 1200 Heating of the electrons at the drain
  mt1 3.5 Shape of that heating by the drain voltage
  mt2 9.9 The same by the gate voltage
  mv1 3 Shape of the correction
  ck1 1 Knee of the heating
  ck2 0 Its dependence on the gate drive
  cm1 3 Second knee
  cm2 0 Its dependence on the gate drive
  cm3 0.17 The same by the drain voltage
  a1 0 Correction current
  a2 0 Its dependence on the drain voltage
`);
const HFET_SIMPLE = read(`${HETERO}
  ggr 0 Reverse conductance of the gate per area
  js 0 Current density of the gate junctions, in A/m2
  n 5 Their emission coefficient
  cf 0 Capacitance at each edge of the gate
  knmax 0 Fall of nmax per degree
`);

/** HICUM Level 2, version 2.4.0. */
const HICUM = read(`
  level 1 8 for this model
  c10 2e-30 GICCR constant
  qp0 2e-14 Zero-bias hole charge
  ich 0 High-current correction for 2D and 3D effects
  hf0 1 Weight of the low-current minority charge
  hfe 1 Emitter minority charge weight in HBTs
  hfc 1 Collector minority charge weight in HBTs
  hjei 1 B-E depletion charge weight in HBTs
  ahjei 0 Slope of hjei with vbe
  rhjei 1 Smoothing of hjei at high voltage
  hjci 1 B-C depletion charge weight in HBTs
  ibeis 1e-18 Internal B-E saturation current
  mbei 1 Internal B-E current ideality factor
  ireis 0 Internal B-E recombination saturation current
  mrei 2 Internal B-E recombination ideality factor
  ibeps 0 Peripheral B-E saturation current
  mbep 1 Peripheral B-E current ideality factor
  ireps 0 Peripheral B-E recombination saturation current
  mrep 2 Peripheral B-E recombination ideality factor
  mcf 1 Non-ideality factor of the transfer current in III-V HBTs
  tbhrec 0 Base recombination time at the B-C barrier
  ibcis 1e-16 Internal B-C saturation current
  mbci 1 Internal B-C current ideality factor
  ibcxs 0 External B-C saturation current
  mbcx 1 External B-C current ideality factor
  ibets 0 B-E tunnelling saturation current
  abet 40 Exponent factor of the tunnelling current
  favl 0 Avalanche current factor
  qavl 0 Exponent factor of the avalanche current
  kavl 0 Factor for strong avalanche
  alkav 0 Temperature coefficient of kavl
  alfav 0 Temperature coefficient of favl
  alqav 0 Temperature coefficient of qavl
  rbi0 0 Zero-bias internal base resistance
  rbx 0 External base series resistance
  fgeo 0.6557 Factor for the geometry of emitter current crowding
  fdqr0 0 Correction for modulation by B-E and B-C space charge
  fcrbi 0 Ratio of shunt to total internal capacitance
  fqi 1 Ratio of internal to total minority charge
  re 0 Emitter series resistance
  rcx 0 External collector series resistance
  itss 0 Substrate transistor transfer saturation current
  msf 1 Forward ideality factor of the substrate transfer current
  iscs 0 C-S diode saturation current
  msc 1 Ideality factor of the C-S diode current
  tsf 0 Transit time of the substrate transistor
  rsu 0 Substrate series resistance
  csu 0 Substrate shunt capacitance
  cjei0 1e-20 Internal B-E zero-bias depletion capacitance
  vdei 0.9 Internal B-E built-in potential
  zei 0.5 Internal B-E grading coefficient
  ajei,aljei 2.5 Ratio of largest to zero-bias internal B-E capacitance
  cjep0 1e-20 Peripheral B-E zero-bias depletion capacitance
  vdep 0.9 Peripheral B-E built-in potential
  zep 0.5 Peripheral B-E grading coefficient
  ajep,aljep 2.5 Ratio of largest to zero-bias peripheral B-E capacitance
  cjci0 1e-20 Internal B-C zero-bias depletion capacitance
  vdci 0.7 Internal B-C built-in potential
  zci 0.4 Internal B-C grading coefficient
  vptci 100 Internal B-C punch-through voltage
  cjcx0 1e-20 External B-C zero-bias depletion capacitance
  vdcx 0.7 External B-C built-in potential
  zcx 0.4 External B-C grading coefficient
  vptcx 100 External B-C punch-through voltage
  fbcpar,fbc 0 Partitioning of the parasitic B-C capacitance
  fbepar,fbe 1 Partitioning of the parasitic B-E capacitance
  cjs0 0 C-S zero-bias depletion capacitance
  vds 0.6 C-S built-in potential
  zs 0.5 C-S grading coefficient
  vpts 100 C-S punch-through voltage
  cscp0 0 Perimeter S-C zero-bias depletion capacitance
  vdsp 0.6 Perimeter S-C built-in potential
  zsp 0.5 Perimeter S-C grading coefficient
  vptsp 100 Perimeter S-C punch-through voltage
  t0 0 Low-current forward transit time at vbc of 0 V
  dt0h 0 Time constant for base and B-C space charge width modulation
  tbvl 0 Time constant for carrier jam at low vce
  tef0 0 Neutral emitter storage time
  gtfe 1 Exponent factor for the current dependence of tef0
  thcs 0 Saturation time constant at high current densities
  ahc,alhc 0.1 Smoothing factor for the current dependence of the transit time
  fthc 0 Partitioning factor between base and collector
  rci0 150 Internal collector resistance at low electric field
  vlim 0.5 Voltage between ohmic and saturation velocity regime
  vces 0.1 Internal C-E saturation voltage
  vpt 100 Collector punch-through voltage
  aick 0.001 Smoothing of the critical current
  delck 2 Fitting factor of the critical current
  tr 0 Storage time for inverse operation
  vcbar 0 Barrier voltage
  icbar 0 Normalisation of the barrier current
  acbar 0.01 Smoothing of the barrier voltage
  cbepar,ceox 0 Total parasitic B-E capacitance
  cbcpar,ccox 0 Total parasitic B-C capacitance
  alqf 0.167 Factor for the additional delay of the minority charge
  alit 0.333 Factor for the additional delay of the transfer current
  kf 0 Flicker noise coefficient
  af 2 Flicker noise exponent
  kfre 0 Flicker noise coefficient of the emitter resistance
  afre 2 Flicker noise exponent of the emitter resistance
  latb 0 Scaling factor for collector current spreading in b_E direction
  latl 0 Scaling factor for collector current spreading in l_E direction
  vgb 1.17 Band gap voltage extrapolated to 0 K
  alt0 0 First-order temperature coefficient of t0
  kt0 0 Second-order temperature coefficient of t0
  zetaci 0 Temperature exponent of rci0
  alvs 0 Temperature coefficient of the saturation velocity
  alces 0 Temperature coefficient of vces
  zetarbi 0 Temperature exponent of rbi0
  zetarbx 0 Temperature exponent of rbx
  zetarcx 0 Temperature exponent of rcx
  zetare 0 Temperature exponent of re
  zetacx 1 Temperature exponent of the mobility in the substrate transistor
  vge 1.17 Effective band gap voltage of the emitter
  vgc 1.17 Effective band gap voltage of the collector
  vgs 1.17 Effective band gap voltage of the substrate
  f1vg -0.000102377 Coefficient K1 of the band gap over temperature
  f2vg 0.00043215 Coefficient K2 of the band gap over temperature
  zetact 3 Exponent coefficient of the transfer current over temperature
  zetabet 3.5 Exponent coefficient of the B-E junction current over temperature
  alb 0 Relative temperature coefficient of the forward current gain
  dvgbe 0 Difference of band gap between base and B-E junction for hjei0 and hf0
  zetahjei 1 Temperature coefficient of ahjei
  zetavgbe 1 Temperature coefficient of hjei0
  rth 0 Thermal resistance
  zetarth 0 Temperature exponent of rth
  alrth 0 First-order temperature coefficient of rth
  cth 0 Thermal capacitance
  flcomp 0 Compatibility with an earlier version, 2.1 or 2.3
  tnom,tref 27 Temperature at which the parameters hold
  tunode 1 Which base node the tunnelling current flows from
  cfbe -1 Where the flicker noise acts: -1 at the inner base, -2 at the peripheral one
  flnqs 0 Vertical non-quasi-static effects
  flcono 0 Correlated noise
  flsh 0 Self-heating: 1 by the main power, 2 by every part
`);

/** The cards of CIDER. Their own parameters are in the guide. */
const DOPED = `
  x.mesh - Card: a line of the mesh, by location or width in um, and number, node, or the first and last step h.start and h.end
  domain - Card: num and material of a part of the device
  material - Card: silicon, polysilicon, gaas, oxide, nitride or insulator, with its constants
  doping - Card: unif, lin, gauss, erfc, exp or the file of ascii; n.type or p.type; conc in 1/cm3; its place in um
  models - Card: the effects bgn, srh, conctau, auger, avalanche, concmob, fieldmob and tempmob; in two dimensions also surfmob, transmob and matchmob
  mobility - Card: the formulas and constants of the mobility
  method - Card: itlim, the iterations within the device
`;
/** The cards that only two dimensions have. */
const PLANE = `\
  y.mesh - Card: a line of the mesh across the others, as x.mesh; y grows downwards
  electrode - Card: num of a contact in the order of the nodes, and its place in um
  contact - Card: num and workf, the work function of a gate
  interface - Card: domain and neighbor, with qf, the charge between them, sn and sp, and layer.width of a surface layer
  boundary - Card: the same at the edges of a domain
`;
const DOPED_DIODE = read(`
  level 1 1 for one dimension, 2 for two
  options - Card: defa, the cross section, or with level 2 defw, the width; tnom${DOPED}${PLANE}`);
const DOPED_TRANSISTOR = read(`
  level 1 1 for one dimension, 2 for two
  options - Card: defa, the cross section; base.depth in um, base.area and base.length of the base contact; with level 2 only defw, the width; tnom${DOPED}${PLANE}`);
const DOPED_MOSFET = read(`
  options - Card: defw, the width, and tnom${DOPED}${PLANE}`);

const GATE = read(`
  rise_delay 1n Delay to 1
  fall_delay 1n Delay to 0
  inertial_delay false Whether shorter pulses disappear
`);

const STORAGE = `
  set_delay 1n Delay from set
  reset_delay 1n Delay from reset
  ic 0 State at the start: 0, 1, or 2 for unknown
  rise_delay 1n Further delay to 1
  fall_delay 1n Further delay to 0
`;

/** Models of elements with a letter of their own. */
export const DEVICE_MODELS: readonly ModelReference[] = [
  { types: ["d"], title: "Junction diode", parameters: DIODE },
  { types: ["numd"], title: "Diode from its doping; each line after the first is a card", parameters: DOPED_DIODE },
  {
    types: ["nbjt"],
    title: "Bipolar transistor from its doping; each line after the first is a card",
    parameters: DOPED_TRANSISTOR,
  },
  { types: ["numos"], title: "MOSFET from its geometry and doping; each line after the first is a card", parameters: DOPED_MOSFET },
  { types: ["npn", "pnp"], title: "Bipolar transistor, Gummel-Poon", parameters: BIPOLAR },
  { types: ["npn", "pnp"], levels: ["4", "9"], title: "Bipolar transistor, VBIC", parameters: VBIC },
  { types: ["npn", "pnp"], levels: ["8"], title: "Bipolar transistor, HICUM Level 2", parameters: HICUM },
  { types: ["njf", "pjf"], title: "JFET, Shichman-Hodges", parameters: JFET },
  { types: ["njf", "pjf"], levels: ["2"], title: "JFET, Parker-Skellern", parameters: PARKER },
  { types: ["nmf", "pmf"], title: "MESFET, Statz", parameters: MESFET },
  { types: ["nmf", "pmf"], levels: ["2"], title: "MESFET of Shur, uniform doping", parameters: MESFET_UNIFORM },
  { types: ["nmf", "pmf"], levels: ["3"], title: "MESFET of Shur, delta doping", parameters: MESFET_DELTA },
  { types: ["nmf", "pmf"], levels: ["4"], title: "MESFET of Shur, sheet of charge", parameters: MESFET_SHEET },
  { types: ["nhfet", "phfet"], title: "HFET of Shur", parameters: HFET_FULL },
  { types: ["nhfet", "phfet"], levels: ["6"], title: "HFET of Shur with a simple gate", parameters: HFET_SIMPLE },
  { types: ["gasfet"], title: "GaAs transistor of PSpice, Curtice to TOM-2", parameters: GASFET },
  { types: ["gasfet"], levels: ["4"], title: "GaAs transistor of PSpice, Parker-Skellern", parameters: GASFET_PARKER },
  { types: ["nigbt"], title: "IGBT, Hefner", parameters: IGBT },
  { types: ["nmos", "pmos"], title: "MOSFET, levels 1 to 3 and 9", parameters: MOSFET },
  { types: ["nmos", "pmos"], levels: ["6"], title: "MOSFET, Sakurai-Newton", parameters: POWER_LAW },
  { types: ["vdmos", "vdmosn", "vdmosp"], title: "Vertical power MOSFET", parameters: POWER_MOSFET },
  {
    types: ["sw"],
    title: "Voltage-controlled switch",
    parameters: read(`
      vt 0 Threshold voltage
      vh 0 Hysteresis voltage
      ron 1 Resistance when closed
      roff 1e12 Resistance when open
    `),
  },
  {
    types: ["csw"],
    title: "Current-controlled switch",
    parameters: read(`
      it 0 Threshold current
      ih 0 Hysteresis current
      ron 1 Resistance when closed
      roff 1e12 Resistance when open
    `),
  },
  {
    types: ["vswitch"],
    title: "Voltage-controlled switch without steps, of PSpice",
    parameters: read(`
      von 1 Control voltage when closed
      voff 0 Control voltage when open
      ron 1 Resistance when closed
      roff 1e6 Resistance when open
    `),
  },
  {
    types: ["iswitch"],
    title: "Current-controlled switch without steps, of PSpice",
    parameters: read(`
      ion 1m Control current when closed
      ioff 0 Control current when open
      ron 1 Resistance when closed
      roff 1e6 Resistance when open
    `),
  },
  {
    types: ["ltra"],
    title: "Lossy transmission line",
    parameters: read(`
      len - Length; needed
      r 0 Series resistance per length
      l 0 Series inductance per length
      g 0 Conductance across the line per length
      c 0 Capacitance across the line per length
    `),
  },
  {
    types: ["txl"],
    title: "Lossy transmission line, simple form",
    parameters: read(`
      length - Length; needed unless the element has len
      r 0 Series resistance per length
      l 0 Series inductance per length
      g 0 Conductance across the line per length
      c 0 Capacitance across the line per length; with gd, at 1 GHz
      rs 0 Skin effect per length: the resistance grows by rs*sqrt(f), in ohm/sqrt(Hz)
      gd 0 Losses of the dielectric per length: the conductance grows by gd*f, in S/Hz
      fgd 1e13 Frequency above which the conductance stops growing
    `),
  },
  {
    types: ["cpl"],
    title: "Coupled transmission lines",
    parameters: read(`
      length - Length; needed unless the element has len
      r 0 Resistances per length: the matrix from its diagonal to the right, row by row
      l 0 Inductances per length, in the same order
      g 0 Conductances per length; negative between two conductors
      c - Capacitances per length; negative between two conductors
      rs 0 Skin effect per length, times sqrt(f), in the same order
      gd 0 Losses of the dielectric per length, times f; negative between two conductors
      fgd 1e13 Frequency above which the conductances stop growing
    `),
  },
  {
    types: ["urc"],
    title: "RC line in sections",
    parameters: read(`
      rperl 1000 Resistance per metre
      cperl 1p Capacitance per metre
      k 1.5 Factor in size from one section to the next
      fmax 1g Highest frequency of interest; more sections above
      isperl 0 Saturation current per metre; above zero there are diodes
      rsperl 0 Series resistance of the diodes per metre
    `),
  },
  { types: ["ugate"], title: "Delays of digital gates of PSpice", parameters: times(GATE_TIMES) },
  {
    types: ["utgate"],
    title: "Delays of tristate gates of PSpice",
    parameters: times(`${GATE_TIMES.trimEnd()}
      tphz Delay from high to off
      tplz Delay from low to off
      tpzh Delay from off to high
      tpzl Delay from off to low
    `),
  },
  {
    types: ["ueff"],
    title: "Delays of flip-flops of PSpice",
    parameters: times(`
      tpclkqlh Delay from the clock to an output that goes high
      tpclkqhl Delay from the clock to an output that goes low
      ${PRESET_TIMES.trim()}
      tsudclk Setup time of the data, which is not checked
      thdclk Hold time of the data, which is not checked
      tsupcclkh Setup time of preset and clear, which is not checked
      twclkl Shortest low clock, which is not checked
      twclkh Shortest high clock, which is not checked
      tsuceclk Setup time of the clock enable, which is not checked
      thceclk Hold time of the clock enable, which is not checked
    `),
  },
  {
    types: ["ugff"],
    title: "Delays of latches of PSpice",
    parameters: times(`
      tpdqlh Delay from the data to an output that goes high
      tpdqhl Delay from the data to an output that goes low
      tpgqlh Delay from the gate to an output that goes high
      tpgqhl Delay from the gate to an output that goes low
      ${PRESET_TIMES.trim()}
      tsudg Setup time of the data, which is not checked
      thdg Hold time of the data, which is not checked
      tsupcgh Setup time of preset and clear, which is not checked
      twgh Shortest high gate, which is not checked
    `),
  },
  { types: ["udly"], title: "Delay of a digital delay line of PSpice", parameters: times("dly Delay") },
  {
    types: ["urom"],
    title: "Delays of ROM, a memory of PSpice",
    parameters: times(`${ADDRESS_TIMES.trimEnd()}
      tpedh Delay from the enable to an output that goes high
      tpedl Delay from the enable to an output that goes low
      tpedhz Delay from the enable to off, from high
      tpedlz Delay from the enable to off, from low
    `),
  },
  {
    types: ["uram", "urwm"],
    title: "Delays and limits of RAM, a memory of PSpice",
    parameters: times(`${ADDRESS_TIMES.trimEnd()}
      tperdh Delay from the read enable to an output that goes high
      tperdl Delay from the read enable to an output that goes low
      tperdhz Delay from the read enable to off, from high
      tperdlz Delay from the read enable to off, from low
      tsuaew Setup time of the address before the write enable rises
      thaew Hold time of the address after the write enable falls
      tsudew Setup time of the data before the write enable rises
      thdew Hold time of the data after the write enable falls
      twewh Shortest high write enable
      twewl Shortest low write enable
    `),
  },
  {
    types: ["upld"],
    title: "Delays and fuses of logic arrays of PSpice",
    parameters: [
      ...times(GATE_TIMES),
      ...read(`
        offset 0 Fuse of the first input in a JEDEC file
        compoffset 1 Fuse of its complement
        inscale - Fuses from one input to the next: 1, or 2 with complements
        outscale - Fuses from one output to the next: as many as columns
      `),
    ],
  },
  {
    types: ["uadc"],
    title: "Times of ADC, a converter of PSpice",
    parameters: times(`
      tpcs Delay from convert to the status
      tpsd Delay from the status to valid data
      tpds Delay from valid data to the end of the status
    `),
  },
  {
    types: ["udac"],
    title: "Time of DAC, a converter of PSpice",
    parameters: times("tsw Time until the output has its new voltage; 10n without any"),
  },
  { types: ["ubtg"], title: "Transfer gates NBTG and PBTG of PSpice, without parameters", parameters: [] },
  {
    types: ["uio"],
    title: "Inputs and outputs of digital devices of PSpice",
    parameters: read(`
      drvh 50 Output resistance when high; a lower one wins on a shared node
      drvl 50 Output resistance when low
      drvz 250k Output resistance when off, on an analog node
      inld 0 Capacitance of an input
      outld 0 Capacitance of an output
      tpwrt - Shortest pulse that makes an output unknown; as the delay by default
      ${numbered(4, `
        atod atoddefault Subcircuit at an input on an analog node, for this interface level
        dtoa dtoadefault Subcircuit at an output on an analog node, for this interface level
        tswlh 0 Time that a rising output needs in the subcircuit; its delay is as much shorter
        tswhl 0 The same for a falling output
      `, 1)}
      digpower digifpwr Subcircuit of the supply
      inr 30k Resistance of an input, for nodes that store charge
      tstoremn 1m Storage time from which on a node stores charge, which is not simulated
    `),
  },
  {
    types: ["dinput"],
    title: "Digital input of PSpice: from a digital to an analog node",
    parameters: read(`
      clo 0 Capacitance to the low node
      chi 0 Capacitance to the high node
      ${numbered(STATES, `
        s-name - Name of the state: 0, 1, X, R, F or Z
        s-tsw 0 Time to reach the resistances of the state
        s-rlo - Resistance to the low node
        s-rhi - Resistance to the high node
      `)}
    `),
  },
  {
    types: ["doutput"],
    title: "Digital output of PSpice: from an analog to a digital node",
    parameters: read(`
      rload - Resistance between the nodes; 1/gmin by default
      cload 0 Capacitance between the nodes
      timestep 1n Accuracy of the times at which the state changes
      sxname - State outside of all ranges; the nearest one by default
      ${numbered(STATES, `
        s-name - Name of the state: 0, 1, X, R, F or Z
        s-vlo - Lowest voltage of the state
        s-vhi - Highest voltage of the state
      `)}
    `),
  },
  {
    types: ["r", "res"],
    title: "Resistor",
    parameters: read(`
      rsh 0 Sheet resistance
      r,res,resistance - Resistance, when the element gives none
      w,defw 10u Width in metres
      l 10u Length in metres
      narrow,dw 0 Narrowing by etching
      short,dlr 0 Shortening by etching
      tc1,tc1r 0 Temperature coefficient
      tc2,tc2r 0 Quadratic temperature coefficient
      tce - Exponential temperature coefficient
      kf 0 Flicker noise coefficient
      af 1 Flicker noise exponent
      tnom,tref - Temperature at which the parameters hold
    `),
  },
  {
    types: ["c", "cap"],
    title: "Capacitor",
    parameters: read(`
      cap - Capacitance, when the element gives none
      cj,cox - Capacitance per m²
      cjsw,capsw 0 Sidewall capacitance per metre
      w,defw 10u Width in metres
      l,defl 0 Length in metres
      narrow 0 Narrowing by etching
      short 0 Shortening by etching
      di - Relative permittivity
      thick - Thickness of the insulator in metres
      tc1 0 Temperature coefficient
      tc2 0 Quadratic temperature coefficient
      tnom,tref - Temperature at which the parameters hold
    `),
  },
  {
    types: ["l", "ind"],
    title: "Inductor",
    parameters: read(`
      tc1 0 Temperature coefficient
      tc2 0 Quadratic temperature coefficient
      tnom,tref - Temperature at which the parameters hold
    `),
  },
];

/** Models of `A` elements. */
export const CODE_MODELS: readonly ModelReference[] = [
  {
    types: ["d_buffer", "d_inverter", "d_and", "d_nand", "d_or", "d_nor", "d_xor", "d_xnor"],
    title: "Digital gate",
    parameters: GATE,
  },
  {
    types: ["d_tristate"],
    title: "Tristate buffer",
    parameters: read(`
      delay 1n Delay
      inertial_delay false Whether shorter pulses disappear
    `),
  },
  { types: ["d_dff"], title: "D flip-flop", parameters: read(`clk_delay 1n Delay from the clock${STORAGE}`) },
  {
    types: ["d_dlatch"],
    title: "D latch",
    parameters: read(`
      data_delay 1n Delay from data
      enable_delay 1n Delay from enable${STORAGE}`),
  },
  {
    types: ["d_jkff", "d_tff", "d_srff"],
    title: "JK, toggle and SR flip-flop",
    parameters: read(`clk_delay 1n Delay from the clock${STORAGE}`),
  },
  {
    types: ["d_srlatch"],
    title: "SR latch",
    parameters: read(`
      sr_delay 1n Delay from s and r
      enable_delay 1n Delay from enable${STORAGE}`),
  },
  { types: ["d_pullup", "d_pulldown"], title: "Weak 1 or 0 on a digital node", parameters: [] },
  {
    types: ["d_open_c"],
    title: "Buffer with an open collector",
    parameters: read(`
      open_delay 1n Delay until the output lets go
      fall_delay 1n Delay to 0
      inertial_delay false Whether shorter pulses disappear
    `),
  },
  {
    types: ["d_open_e"],
    title: "Buffer with an open emitter",
    parameters: read(`
      rise_delay 1n Delay to 1
      open_delay 1n Delay until the output lets go
      inertial_delay false Whether shorter pulses disappear
    `),
  },
  {
    types: ["d_fdiv"],
    title: "Frequency divider",
    parameters: read(`
      div_factor 2 Periods of the input for one of the output
      high_cycles 1 Periods of the input for which the output is 1
      i_count 0 Edges counted at the start
      rise_delay 1n Delay to 1
      fall_delay 1n Delay to 0
    `),
  },
  {
    types: ["d_lut"],
    title: "Table for one digital output",
    parameters: read(`
      table_values - Text with 0, 1 or X for each combination, the first input counting least; needed
      rise_delay 1n Delay to 1
      fall_delay 1n Delay to 0
    `),
  },
  {
    types: ["d_genlut"],
    title: "Table for several digital outputs",
    parameters: read(`
      table_values - Text with 0, 1, X or Z for all combinations of the first output, then of the next; needed
      rise_delay 1n Delay of each output to 1, as a list
      fall_delay 1n Delay of each output to 0, as a list
      input_delay 0 Further delay of each input, as a list
    `),
  },
  {
    types: ["d_state"],
    title: "State machine from a file",
    parameters: read(`
      state_file state.txt File with the states
      reset_state 0 State at the start and after a reset
      clk_delay 1n Delay from the clock
      reset_delay 1n Delay from the reset
    `),
  },
  {
    types: ["d_ram"],
    title: "Memory with an address",
    parameters: read(`
      select_value 1 Number on the select lines at which it works
      ic 2 Level of all bits at the start: 0, 1, or 2 for unknown
      read_delay 100n Delay to the outputs
    `),
  },
  {
    types: ["d_osc"],
    title: "Digital oscillator that an input tunes",
    parameters: read(`
      cntl_array [0,1] Inputs of the frequency table
      freq_array [1meg,2meg] Frequencies for these inputs
      duty_cycle 0.5 Share of the period in which it is 1
      init_phase 0 Phase at the start in degrees
      rise_delay 1n Delay to 1
      fall_delay 1n Delay to 0
    `),
  },
  {
    types: ["d_pwm"],
    title: "Digital pulses whose width an input sets",
    parameters: read(`
      cntl_array [-1,1] Inputs of the duty cycle table
      dc_array [0,1] Duty cycles for these inputs
      frequency 1meg Frequency
      init_phase 0 Phase at the start in degrees
      rise_delay 1n Delay to 1
      fall_delay 1n Delay to 0
    `),
  },
  {
    types: ["d_source"],
    title: "Digital signals from a table or a value change dump",
    parameters: read(`
      input_file source.txt File with the table, or the VCD file
      signals - Names to play from a VCD file, as in "bench.clk bench.d[3:0]"
    `),
  },
  {
    types: ["adc_bridge"],
    title: "From voltages to digital nodes",
    parameters: read(`
      in_low 0.1 Highest voltage that is 0
      in_high 0.9 Lowest voltage that is 1
      rise_delay 1n Delay to 1
      fall_delay 1n Delay to 0
    `),
  },
  {
    types: ["dac_bridge"],
    title: "From digital nodes to voltages",
    parameters: read(`
      out_low 0 Voltage for 0
      out_high 1 Voltage for 1
      out_undef - Voltage for unknown, halfway without it
      t_rise 1n Time from low to high
      t_fall 1n Time from high to low
    `),
  },
  {
    types: ["bidi_bridge"],
    title: "Between voltages and digital nodes in both directions",
    parameters: read(`
      direction 2 0 to the analog side, 1 to the digital side, 2 as the port dir says
      in_low 0.1 Highest voltage that is 0
      in_high 0.9 Lowest voltage that is 1
      rise_delay 1n Delay to 1
      fall_delay 1n Delay to 0
      strength 0 Of the digital output: 0 strong, 1 resistive, 2 high impedance
      out_low 0 Voltage for 0
      out_high 3.3 Voltage for 1
      drive_low 20m Largest current towards out_low in amperes
      drive_high 20m Largest current towards out_high in amperes
      r_stl 20 Resistance of a strong 0
      r_sth 20 Resistance of a strong 1
      r_low 10k Resistance of a resistive 0
      r_high 10k Resistance of a resistive 1
      t_rise 1n Time to turn the current for 1 on or off
      t_fall 1n Time to turn the current for 0 on or off
    `),
  },
  {
    types: ["d_to_real"],
    title: "From digital levels to real numbers",
    parameters: read(`
      zero 0 Number for 0
      one 1 Number for 1
      delay 1n Delay
    `),
  },
  {
    types: ["real_delay"],
    title: "Real number held from clock to clock",
    parameters: read(`
      delay 1n Delay from the clock
    `),
  },
  {
    types: ["real_gain"],
    title: "Amplifier for real numbers",
    parameters: read(`
      in_offset 0 Offset added to the input
      gain 1 Gain
      out_offset 0 Offset added to the output
      delay 1n Delay
      ic 0 Output at the start
    `),
  },
  {
    types: ["real_to_v"],
    title: "From real numbers to voltages",
    parameters: read(`
      gain 1 Volts for each one of the number
      transition_time 1n Time that a change takes
    `),
  },
  {
    types: ["gain"],
    title: "Amplifier block",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      out_offset 0 Offset added to the output
      noise_voltage 0 Noise of the output, in V per root of Hz
      noise_current 0 Noise current at the input, in A per root of Hz
      noise_corner 0 Frequency below which flicker noise dominates
      noise_exponent 1 Exponent of the flicker noise
    `),
  },
  {
    types: ["summer"],
    title: "Summing block",
    parameters: read(`
      in_gain 1 Gain of each input, as a list [1 -1]
      in_offset 0 Offset of each input, as a list
      out_gain 1 Gain of the sum
      out_offset 0 Offset added to the output
    `),
  },
  {
    types: ["limit"],
    title: "Limiter block",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      out_lower_limit - Lowest output; needed
      out_upper_limit - Highest output; needed
      limit_range 1u How far from a limit the corner is rounded
      fraction false Whether limit_range is a share of the output range
    `),
  },
  {
    types: ["s_xfer"],
    title: "Transfer function in s",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      num_coeff - Numerator as a list, highest power first
      den_coeff - Denominator as a list, highest power first
      int_ic - Start values of the integrators, as a list
      denormalized_freq 1 Radians per second by which s is divided
    `),
  },
  {
    types: ["mult"],
    title: "Multiplier block",
    parameters: read(`
      in_gain 1 Gain of each input, as a list [1 -1]
      in_offset 0 Offset of each input, as a list
      out_gain 1 Gain of the product
      out_offset 0 Offset added to the output
    `),
  },
  {
    types: ["divide"],
    title: "Divider block",
    parameters: read(`
      num_offset 0 Offset added to the numerator
      num_gain 1 Gain of the numerator
      den_offset 0 Offset added to the denominator
      den_gain 1 Gain of the denominator
      den_lower_limit 1e-10 Least distance of the denominator from zero
      den_domain 1e-16 How far from that limit the corner is rounded
      fraction false Whether den_domain is a share of den_lower_limit
      out_gain 1 Gain of the quotient
      out_offset 0 Offset added to the output
    `),
  },
  {
    types: ["climit"],
    title: "Limiter with limits from inputs",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      upper_delta 0 Distance below the upper limit
      lower_delta 0 Distance above the lower limit
      limit_range 1u How far from a limit the corner is rounded
      fraction false Whether limit_range is a share of the output range
    `),
  },
  {
    types: ["ilimit"],
    title: "Amplifier with supplies and a current limit",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      r_out_source 1 Output resistance when current flows out
      r_out_sink 1 Output resistance when current flows in
      i_limit_source 10m Largest current that flows out
      i_limit_sink 10m Largest current that flows in
      v_pwr_range 1u How far from a supply the corner is rounded
      i_source_range 1n The same for i_limit_source
      i_sink_range 1n The same for i_limit_sink
      r_out_domain 1n Voltage over which the resistance changes
    `),
  },
  {
    types: ["pwl"],
    title: "Table of straight lines",
    parameters: read(`
      x_array - Inputs as a list, rising
      y_array - Outputs for these inputs, as a list
      input_domain 0.01 How far from a point the corner is rounded
      fraction true Whether input_domain is a share of the shorter line
      limit false Whether the output stays level beyond the ends
    `),
  },
  {
    types: ["spice2poly"],
    title: "Polynomial in several inputs",
    parameters: read(`
      coef - Coefficients in the order of poly, as a list with at least two
      m 1 Factor of the output
    `),
  },
  {
    types: ["multi_input_pwl"],
    title: "Table for the smallest or largest input",
    parameters: read(`
      x - Inputs as a list, rising
      y - Outputs for these inputs, as a list
      model and Which input counts: "and", "nand", "or" or "nor"
    `),
  },
  {
    types: ["hyst"],
    title: "Hysteresis block",
    parameters: read(`
      in_low 0 Input where the rise begins
      in_high 1 Input where the rise ends
      hyst 0.1 Shift of the curve for a rising and a falling input
      out_lower_limit 0 Lowest output
      out_upper_limit 1 Highest output
      input_domain 0.01 How far from a point the corner is rounded
      fraction true Whether input_domain is a share of the shorter line
    `),
  },
  {
    types: ["slew"],
    title: "Slew rate limiter",
    parameters: read(`
      rise_slope 1e-9 Fastest rise per second
      fall_slope 1e-9 Fastest fall per second
    `),
  },
  {
    types: ["int"],
    title: "Integrator",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      out_ic 0 Value at the start
      out_lower_limit - Lowest output, if there are limits
      out_upper_limit - Highest output, if there are limits
      limit_range 1u How far from a limit the corner is rounded
    `),
  },
  {
    types: ["d_dt"],
    title: "Differentiator",
    parameters: read(`
      gain 1 Gain
      out_offset 0 Offset added to the output
      out_lower_limit - Lowest output, if there are limits
      out_upper_limit - Highest output, if there are limits
      limit_range 1u How far from a limit the corner is rounded
    `),
  },
  {
    types: ["delay"],
    title: "Delay line",
    parameters: read(`
      delay 0 Delay in seconds
      has_delay_cnt false Whether the port cntrl sets the delay
      delmin 0 Delay when cntrl is 0
      delmax - Delay when cntrl is 1; the stop time of .tran without it
    `),
  },
  {
    types: ["sine"],
    title: "Sine oscillator that an input tunes",
    parameters: read(`
      cntl_array [0,1] Inputs of the frequency table
      freq_array [1k,2k] Frequencies for these inputs
      out_low -1 Lowest output
      out_high 1 Highest output
    `),
  },
  {
    types: ["triangle"],
    title: "Triangle oscillator that an input tunes",
    parameters: read(`
      cntl_array [0,1] Inputs of the frequency table
      freq_array [1k,2k] Frequencies for these inputs
      out_low -1 Lowest output
      out_high 1 Highest output
      duty_cycle 0.5 Share of the period in which it rises
    `),
  },
  {
    types: ["square"],
    title: "Square oscillator that an input tunes",
    parameters: read(`
      cntl_array [0,1] Inputs of the frequency table
      freq_array [1k,2k] Frequencies for these inputs
      out_low -1 Lowest output
      out_high 1 Highest output
      duty_cycle 0.5 Share of the period in which it is high
      rise_time 1n Time from low to high
      fall_time 1n Time from high to low
    `),
  },
  {
    types: ["oneshot"],
    title: "Single pulse after a clock edge",
    parameters: read(`
      cntl_array [0,1] Inputs of the width table
      pw_array [1u,1] Pulse widths for these inputs
      clk_trig 0.5 Clock level that starts a pulse
      pos_edge_trig true Whether a rising clock starts it
      retrig false Whether another edge starts the width again
      out_low 0 Output at rest
      out_high 1 Output during the pulse
      rise_delay 1n Delay from the clock to the rise
      rise_time 1n Time from low to high
      fall_delay 1n Delay to the fall
      fall_time 1n Time from high to low
    `),
  },
  {
    types: ["seegen"],
    title: "Current pulses of particles that hit a chip",
    parameters: read(`
      tdelay 0 Start of the first pulse
      tperiod - Time between two pulses; needed without scaling and scdelay
      trise 20p Time constant of the rise
      tfall 500p Time constant of the fall
      inull 0 Current of the pulse; 0 computes it from let
      let 10 Energy that the particle loses in MeV cm²/mg
      cdepth 1 Depth that collects the charge in micrometres
      angle 0 Angle of the particle in radians
      ctrlthres 0.5 Level of the port ctrl that starts the pulses
      perlim true Whether there is only one pulse for each output
      scaling - Shares of the current for outputs that are hit together
      scdelay - Delays of these outputs
    `),
  },
  {
    types: ["tline"],
    title: "Transmission line by its impedance and length",
    parameters: read(`
      l 1 Length in metres
      z 50 Impedance in ohms
      a 0 Attenuation in decibels per metre
    `),
  },
  {
    types: ["cpline"],
    title: "Two coupled lines by their even and odd wave",
    parameters: read(`
      l 1 Length in metres
      ze 50 Impedance of the even wave in ohms
      zo 50 Impedance of the odd wave in ohms
      ae 0 Attenuation of the even wave in decibels per metre
      ao 0 Attenuation of the odd wave in decibels per metre
      ere 1 Effective permittivity of the even wave
      ero 1 Effective permittivity of the odd wave
    `),
  },
  {
    types: ["mlin"],
    title: "Microstrip line",
    parameters: read(`
      model 0 Formulas at rest: 0 Hammerstad, 2 Wheeler, 3 Schneider
      disp 0 Formulas over frequency, from 0 Kirschning to 6 Pramanick
      l 10m Length in metres
      ${SUBSTRATE}
      tranmodel 0 Over time: 0 a wire, 1 a line without losses
    `),
  },
  {
    types: ["cpmlin"],
    title: "Two coupled microstrip lines",
    parameters: read(`
      model 0 Formulas at rest: 0 Hammerstad, 1 Kirschning
      disp 0 Formulas over frequency: 0 Kirschning, 4 Getsinger
      l 1 Length in metres
      s 1m Gap between the strips in metres
      ${SUBSTRATE}
      tranmodel 0 Over time: 0 a wire, 1 a line without losses
    `),
  },
  {
    types: ["msopen"],
    title: "Open end of a microstrip line",
    parameters: read(`
      msopen_model 0 Formulas of the end: 0 Kirschning, 1 Hammerstad
      model 0 Formulas of the strip at rest: 0 Hammerstad, 2 Wheeler, 3 Schneider
      disp 0 Formulas over frequency, from 0 Kirschning to 6 Pramanick
      w 1m Width in metres
      h 1m Height of the substrate in metres
      er 9.8 Permittivity of the substrate
      t 35u Thickness of the metal in metres
    `),
  },
  {
    types: ["astate"],
    title: "Input some time steps ago",
    parameters: read(`
      astate_no 1 Number of time steps, from 0 to 3
    `),
  },
  {
    types: ["pwlts"],
    title: "Source of straight lines over time",
    parameters: read(`
      x_array - Times as a list, rising
      y_array - Outputs at these times, as a list
      input_domain 0.01 How far from a point the corner is rounded
      fraction true Whether input_domain is a share of the shorter line
      limit false Whether the output stays level beyond the ends
    `),
  },
  {
    types: ["filesource"],
    title: "Waveforms from a file",
    parameters: read(`
      file filesource.txt File with a time and a value for each output in a line
      timeoffset 0 Offset added to the time
      timescale 1 Factor of the time
      timerelative false Whether the file has the time since the line before
      amplstep false Whether the output stays until the next time
      amploffset 0 Offset of each output, as a list
      amplscale 1 Factor of each output, as a list
    `),
  },
  {
    types: ["xfer"],
    title: "Response from a table over frequency",
    parameters: read(`
      table - Frequency and a pair of numbers for each point, as a list
      file - Touchstone file to use instead
      r_i false Whether a pair is a real and an imaginary part
      db true Whether the magnitude is in decibels
      rad false Whether the phase is in radians
      span 3 Numbers in a row
      offset 1 Place of the pair in the row
    `),
  },
  {
    types: ["table2d"],
    title: "Table with two inputs",
    parameters: read(`
      file 2D-table-model.txt File with the table
      offset 0 Offset added to the output
      gain 1 Factor of the table
    `),
  },
  {
    types: ["table3d"],
    title: "Table with three inputs",
    parameters: read(`
      file 3D-table-model.txt File with the table
      offset 0 Offset added to the output
      gain 1 Factor of the table
    `),
  },
  {
    types: ["ota"],
    title: "Transconductance amplifier with noise",
    parameters: read(`
      gm 1m Transconductance
      rout 1e12 Output resistance
      rin 1e12 Input resistance
      en 0 Input voltage noise, in V per root of Hz
      enk 0 Frequency below which its flicker noise dominates
      in_noise 0 Input current noise, in A per root of Hz
      ink 0 Frequency below which its flicker noise dominates
      incm 0 Noise current from each input to ground, in A per root of Hz
      incmk 0 Frequency below which its flicker noise dominates
      noise_programmatic true Whether it makes noise
    `),
  },
  {
    types: ["potentiometer"],
    title: "Potentiometer",
    parameters: read(`
      position 0.5 Place of the wiper, from 0 to 1
      r 100k Resistance between the ends
      log false Whether the part from r0 falls by equal factors
      log_multiplier 1 Powers of ten that it falls by
    `),
  },
  {
    types: ["memristor"],
    title: "Memristor",
    parameters: read(`
      rmin 10 Smallest resistance
      rmax 10k Largest resistance
      rinit 7k Resistance at the start
      alpha 0 Ohms per volt and second below the threshold
      beta 1 Ohms per volt and second beyond it
      vt 0 Threshold voltage
    `),
  },
  {
    types: ["sidiode"],
    title: "Diode of straight lines",
    parameters: read(`
      ron 1 Resistance when on
      roff - Resistance when off; ron without it
      vfwd 0 Voltage from which it is on
      vrev - Breakdown voltage; none without it
      rrev - Resistance in breakdown; ron without it
      epsilon 0 Voltage over which it turns on
      revepsilon 0 Voltage over which the breakdown begins
      ilimit - Largest current
      revilimit - Largest current in breakdown
    `),
  },
  {
    types: ["aswitch"],
    title: "Resistor that an input sets",
    parameters: read(`
      cntl_off 0 Input at which it is off
      cntl_on 1 Input at which it is on
      r_off 1e12 Resistance when off
      r_on 1 Resistance when on
      log true Whether the resistance changes by equal factors
      limit false Whether it stays constant beyond both ends
    `),
  },
  {
    types: ["pswitch"],
    title: "Smooth switch with an input resistance",
    parameters: read(`
      cntl_off 0 Input at which it is off
      cntl_on 1 Input at which it is on
      r_off 1e12 Resistance when off
      r_on 1 Resistance when on
      r_cntl_in 1e12 Resistance of the control input
      log true Whether the resistance changes by equal factors
    `),
  },
  {
    types: ["zener"],
    title: "Zener diode",
    parameters: read(`
      v_breakdown - Breakdown voltage; needed
      i_breakdown 20m Current at the breakdown voltage
      r_breakdown 1 Resistance in breakdown
      i_rev 1u Leakage current before the breakdown
      i_sat 1e-12 Saturation current
      n_forward 1 Forward emission coefficient
    `),
  },
  {
    types: ["lcouple"],
    title: "Winding on a magnetic circuit",
    parameters: read(`
      num_turns 1 Number of turns
    `),
  },
  {
    types: ["core"],
    title: "Magnetic core",
    parameters: read(`
      mode 1 1 for a table, 2 for hysteresis
      h_array - Field strengths of the table in A/m
      b_array - Flux densities of the table in T
      area - Cross section in m²
      length - Length of the path in m
      in_low 0 Input where the rise begins
      in_high 1 Input where the rise ends
      hyst 0.1 Shift of the curve for a rising and a falling input
      out_lower_limit 0 Lowest flux of the hysteresis
      out_upper_limit 1 Highest flux of the hysteresis
      input_domain 0.01 How far from a point the corner is rounded
      fraction true Whether input_domain is a share of the shorter line
    `),
  },
  {
    types: ["capacitoric", "capacitor"],
    title: "Capacitor with a starting voltage",
    parameters: read(`
      c - Capacitance; needed
      ic 0 Voltage at the operating point
    `),
  },
  {
    types: ["inductoric", "inductor"],
    title: "Inductor with a starting current",
    parameters: read(`
      l - Inductance; needed
      ic 0 Current at the operating point
    `),
  },
  {
    types: ["cmeter"],
    title: "Capacitance at a node",
    parameters: read(`
      gain 1 Volts per farad
    `),
  },
  {
    types: ["lmeter"],
    title: "Inductance at a node",
    parameters: read(`
      gain 1 Volts per henry
    `),
  },
];

export const MODELS: readonly ModelReference[] = [...DEVICE_MODELS, ...CODE_MODELS];

/** By the type, followed by the level where that matters. */
const BY_TYPE = new Map(
  MODELS.flatMap((model) =>
    model.types.flatMap((type) => (model.levels ?? [""]).map((level) => [`${type} ${level}`, model] as const)),
  ),
);

/** The model of a type. `card` is the text of a `.model` statement, whose level can select another one. */
export function findModel(type: string, card = ""): ModelReference | undefined {
  const known = type.toLowerCase();
  const level = /\blevel\s*=\s*(\d+)/i.exec(card)?.[1];
  return BY_TYPE.get(`${known} ${level}`) ?? BY_TYPE.get(`${known} `);
}

export function findParameter(model: ModelReference, name: string): ParameterReference | undefined {
  const wanted = name.toLowerCase();
  return model.parameters.find((known) => known.name === wanted || known.aliases.includes(wanted));
}
