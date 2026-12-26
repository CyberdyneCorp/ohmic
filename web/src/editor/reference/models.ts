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
  jtun 0 Tunnelling current
  ntun 30 Emission coefficient of tunnelling
  tnom,tref - Temperature at which the parameters hold
  level 1 Only 1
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
  level 1 Only 1
`);

const MOSFET = read(`
  vto,vt0 - Threshold voltage
  kp 2e-5 Transconductance factor in A/V²
  gamma - Body effect in square root of V
  phi - Surface potential in volts
  lambda 0 Channel length modulation in 1/V
  tox - Oxide thickness in metres; gates have no capacitance without it
  uo,u0 600 Mobility in cm²/Vs
  nsub - Substrate doping per cm³
  nss 0 Surface states per cm²
  tpg 1 Gate material: 1, 0 or -1
  ld 0 Lateral diffusion in metres
  rd - Drain resistance
  rs - Source resistance
  rsh - Sheet resistance of drain and source
  is 1e-14 Bulk junction saturation current
  js 0 Bulk junction current per m²
  cbd - Bulk-drain capacitance
  cbs - Bulk-source capacitance
  cj 0 Bulk junction capacitance per m²
  mj 0.5 Grading coefficient of cj
  cjsw 0 Sidewall capacitance per metre
  mjsw 0.5 Grading coefficient of cjsw
  pb 0.8 Bulk junction potential
  cgso 0 Gate-source overlap capacitance per metre
  cgdo 0 Gate-drain overlap capacitance per metre
  cgbo 0 Gate-bulk overlap capacitance per metre
  fc 0.5 Where the forward capacitance becomes a line
  kf 0 Flicker noise coefficient
  af 1 Flicker noise exponent
  nlev 2 Which noise equations hold, 0 to 3
  tnom - Temperature at which the parameters hold
  level 1 Only 1
`);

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

export const MODELS: readonly ModelReference[] = [
  { types: ["d"], title: "Junction diode", parameters: DIODE },
  { types: ["npn", "pnp"], title: "Bipolar transistor, Gummel-Poon", parameters: BIPOLAR },
  { types: ["njf", "pjf"], title: "JFET, Shichman-Hodges", parameters: JFET },
  { types: ["nmos", "pmos"], title: "MOSFET, Shichman-Hodges", parameters: MOSFET },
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
    types: ["d_source"],
    title: "Digital signals from a table",
    parameters: read(`input_file source.txt File with the table`),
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
    types: ["gain"],
    title: "Amplifier block",
    parameters: read(`
      gain 1 Gain
      in_offset 0 Offset added to the input
      out_offset 0 Offset added to the output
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
];

const BY_TYPE = new Map(MODELS.flatMap((model) => model.types.map((type) => [type, model] as const)));

export function findModel(type: string): ModelReference | undefined {
  return BY_TYPE.get(type.toLowerCase());
}

export function findParameter(model: ModelReference, name: string): ParameterReference | undefined {
  const wanted = name.toLowerCase();
  return model.parameters.find((known) => known.name === wanted || known.aliases.includes(wanted));
}
