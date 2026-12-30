/** The elements that Ohmic simulates, by the first letter of their name. */

export interface ElementReference {
  letter: string;
  title: string;
  syntax: string;
  summary: string;
  template: string;
  /** How many nodes follow the name. `null` when it varies. */
  nodes: number | null;
  /** The types of `.model` that fit. */
  models: string[];
  /** Names that work as `name=value`. */
  parameters: string[];
}

type Row = [
  letter: string,
  title: string,
  syntax: string,
  summary: string,
  template: string,
  nodes: number | null,
  models: string,
  parameters: string,
];

const ROWS: Row[] = [
  [
    "r",
    "Resistor",
    "R1 a b value [tc1= tc2= temp= m=]",
    "The value in ohms may be an expression of voltages, currents and time.",
    "R${1} ${a} ${b} ${1k}",
    2,
    "r",
    "tc1 tc2 tce temp dtemp m l w ac scale noisy",
  ],
  [
    "c",
    "Capacitor",
    "C1 a b value [ic=]",
    "The value is in farads, and may be an expression. q={expression} gives the charge instead. ic is the voltage at the start of .tran with uic.",
    "C${1} ${a} ${b} ${1n}",
    2,
    "c",
    "ic q tc1 tc2 temp dtemp m l w scale",
  ],
  [
    "l",
    "Inductor",
    "L1 a b value [ic=]",
    "The value is in henries, and may be an expression. flux={expression} gives the flux instead. ic is the current at the start of .tran with uic.",
    "L${1} ${a} ${b} ${1u}",
    2,
    "l",
    "ic flux tc1 tc2 temp dtemp m scale",
  ],
  [
    "k",
    "Coupled inductors",
    "K1 L1 L2 k",
    "Couples inductors as a transformer does. k is from -1 to 1.",
    "K${1} ${L1} ${L2} ${0.99}",
    0,
    "",
    "",
  ],
  [
    "v",
    "Voltage source",
    "V1 + - [dc] value [ac magnitude [phase]] [waveform] [portnum n [z0 ohms]]",
    "Its current i(V1) enters the first node, so a supply shows a negative one.",
    "V${1} ${a} 0 ${5}",
    2,
    "",
    "",
  ],
  [
    "i",
    "Current source",
    "I1 from to [dc] value [ac magnitude [phase]] [waveform]",
    "The current flows through the source from the first node to the second.",
    "I${1} ${from} ${to} ${1m}",
    2,
    "",
    "m",
  ],
  [
    "e",
    "Voltage-controlled voltage source",
    "E1 + - c+ c- gain  or  E1 + - value={expression}",
    "Also takes poly(n), and(n), nand(n), or(n), nor(n), table {expression} (x,y) ... laplace {expression} = {function of s}, which may have a factor exp(-s*T), and freq {expression} = (f,dB,degrees) ... for .ac",
    "E${1} ${out} 0 ${in} 0 ${10}",
    4,
    "",
    "value gain",
  ],
  [
    "g",
    "Voltage-controlled current source",
    "G1 from to c+ c- transconductance  or  G1 from to value={expression}",
    "Also takes poly(n), and(n), nand(n), or(n), nor(n), table {expression} (x,y) ... laplace {expression} = {function of s}, which may have a factor exp(-s*T), and freq {expression} = (f,dB,degrees) ... for .ac",
    "G${1} ${from} ${to} ${in} 0 ${1m}",
    4,
    "",
    "value gain m",
  ],
  [
    "f",
    "Current-controlled current source",
    "F1 from to Vname gain",
    "The controlling current flows through the voltage source Vname.",
    "F${1} ${from} ${to} ${V1} ${10}",
    2,
    "",
    "gain m",
  ],
  [
    "h",
    "Current-controlled voltage source",
    "H1 + - Vname resistance",
    "The controlling current flows through the voltage source Vname.",
    "H${1} ${out} 0 ${V1} ${1k}",
    2,
    "",
    "gain",
  ],
  [
    "b",
    "Expression source, pin of an IBIS file, or GaAs transistor of PSpice",
    "B1 + - v={expression}  or  B1 from to i={expression}  or  B1 supply ground pin in file=name.ibs pin=1  or  B1 supply ground pin inverting in file=name.ibs pair=1  or  B1 d g s model [area]",
    "The expression can read v(a), v(a,b), i(Vname), time and temper. With i=, m= puts equal sources in parallel. With file= it is an input or output of a chip from an IBIS file, named by pin= or model=, or two differential pins, named by the first with pair=, in the corner typ=. With .options dialect=pspice and a model of type gasfet it is a transistor, which takes area, m, temp and dtemp.",
    "B${1} ${out} 0 v={${v(in)*2}}",
    2,
    "gasfet",
    "v i tc1 tc2 temp dtemp m area file component pin pair model typ power drive buffer xv_pu xv_pd ramp_rwf ramp_fwf",
  ],
  [
    "s",
    "Voltage-controlled switch",
    "S1 a b c+ c- model [on|off]",
    "Closes when the voltage from c+ to c- passes vt of its model.",
    "S${1} ${a} ${b} ${control} 0 ${model}",
    4,
    "sw",
    "",
  ],
  [
    "w",
    "Current-controlled switch",
    "W1 a b Vname model [on|off]",
    "Closes when the current through Vname passes it of its model.",
    "W${1} ${a} ${b} ${V1} ${model}",
    2,
    "csw",
    "",
  ],
  [
    "d",
    "Diode",
    "D1 anode cathode [tj] model [area] [thermal]",
    "A junction diode. With thermal it heats itself, and tj is the rise in kelvin. w and l count with a model of level 3 only, where they give area and pj. With a model of type numd it is simulated from its doping, and takes area, m, temp and dtemp, and w in two dimensions.",
    "D${1} ${anode} ${cathode} ${model}",
    2,
    "d",
    "area pj w l m ic temp dtemp",
  ],
  [
    "q",
    "Bipolar transistor",
    "Q1 c b e [substrate [temperature]] model [area]",
    "The Gummel-Poon model, VBIC with level 4 or 9, or HICUM Level 2 with level 8, of type npn or pnp. The last two have a temperature node. With a model of type nbjt it is simulated from its doping, and takes area, m, temp and dtemp, and w in two dimensions.",
    "Q${1} ${c} ${b} ${e} ${model}",
    3,
    "npn pnp",
    "area areab areac m ic icvbe icvce temp dtemp",
  ],
  [
    "j",
    "JFET",
    "J1 d g s model [area]",
    "The Shichman-Hodges model, or that of Parker and Skellern with level 2, of type njf or pjf.",
    "J${1} ${d} ${g} ${s} ${model}",
    3,
    "njf pjf",
    "area m ic temp dtemp",
  ],
  [
    "z",
    "MESFET or HFET, or IGBT of PSpice and LTspice",
    "Z1 d g s model [area]  or  Z1 d g s model w= l= [m=]  or  Z1 c g e model [area= wb= agd= kp= tau= m=]",
    "The model of Statz for GaAs transistors, of type nmf or pmf, or with level 2 to 4 those of Shur. HFETs have the type nhfet or phfet and level 5 or 6. All but the model of Statz take w and l in place of area. In netlists for PSpice it is the IGBT of Hefner, of type nigbt, and in those for LTspice either of them. An IGBT takes area, wb, agd, kp, tau, m, off, temp and dtemp.",
    "Z${1} ${d} ${g} ${s} ${model}",
    3,
    "nmf pmf nhfet phfet nigbt",
    "area w l m ic icvds icvgs ts td wb agd kp tau temp dtemp",
  ],
  [
    "m",
    "MOSFET",
    "M1 d g s b [contact [body [temperature]]] model w= l= [ad= as= pd= ps= m=]",
    "Of type nmos or pmos: levels 1 to 3, 6 and 9, BSIM1 to BSIM4, HiSIM2, HiSIM_HV and BSIMSOI. Only BSIMSOI, whose b is the substrate, and HiSIM_HV, with [substrate [temperature]] after b, have more than four nodes. A model of type vdmos has no node b. With a model of type numos it is simulated from its geometry and doping: w, area, m, temp and dtemp then multiply a width of the model or set the temperature, and l means nothing. The parameters from delvto on belong to these models: nqsmod and geo to BSIM3, and those from soimod on to BSIMSOI. xgl, nsubcdfm, corg and corbnet belong to HiSIM2 and HiSIM_HV, mphdfm to HiSIM2, and those from coselfheat on to HiSIM_HV.",
    "M${1} ${d} ${g} ${s} ${b} ${model} w=${10u} l=${1u}",
    4,
    "nmos pmos numos",
    "w l ad as pd ps nrd nrs m ic icvds icvgs icvbs temp dtemp delvto mulu0 acnqsmod nqsmod geo " +
      "nf min sa sb sd sca scb scc sc rbdb rbsb rbpb rbps rbpd xgw ngcon trnqsmod rbodymod rgatemod geomod rgeomod " +
      "delvt0 wnflag mult_i mult_q mult_fn xgl nsubcdfm mphdfm corg corbnet soimod bjtoff nbc nseg pdbcp psbcp agbcp agbcp2 agbcpd aebcp " +
      "nrb frbody rth0 cth0 icves vbsusr coselfheat cosubnode lover lovers loverld ldrift1 ldrift2 ldrift1s ldrift2s",
  ],
  [
    "t",
    "Lossless transmission line",
    "T1 a b c d z0= td=  or  z0= f= [nl=]",
    "Joins the pair a, b with the pair c, d. With f it is nl wavelengths long at this frequency, or a quarter.",
    "T${1} ${a} 0 ${b} 0 z0=${50} td=${1n}",
    4,
    "",
    "z0 zo td f nl ic",
  ],
  [
    "o",
    "Lossy transmission line, or digital output of PSpice",
    "O1 a b c d model  or  O1 node reference model dgtlnet=digital io",
    "Joins the pair a, b with the pair c, d. The model has the type ltra. With .options dialect=pspice and dgtlnet it turns a voltage into a digital level.",
    "O${1} ${a} 0 ${b} 0 ${model}",
    4,
    "ltra doutput",
    "ic dgtlnet",
  ],
  [
    "y",
    "Lossy transmission line, simple form",
    "Y1 a b c d model [len=]",
    "The same line as O with a model of the type txl. len replaces the length of the model.",
    "Y${1} ${a} 0 ${b} 0 ${model}",
    4,
    "txl",
    "len",
  ],
  [
    "p",
    "Coupled transmission lines",
    "P1 a1 a2 ... ra b1 b2 ... rb model [len=]",
    "The conductors of one end and the node of their return, then the same at the other end. The model has the type cpl.",
    "P${1} ${a1} ${a2} 0 ${b1} ${b2} 0 ${model}",
    null,
    "cpl",
    "len",
  ],
  [
    "n",
    "Digital input of PSpice",
    "N1 node low high model dgtlnet=digital io [is=state]",
    "A digital node drives an analog one through two resistors. Needs .options dialect=pspice.",
    "N${1} ${node} 0 ${vdd} ${model} dgtlnet=${digital} ${io}",
    3,
    "dinput",
    "dgtlnet is",
  ],
  [
    "u",
    "RC line in sections, or digital device of PSpice",
    "U1 a b common model l= [n=]  or  U1 type(parameters) power ground nodes timing io [mntymxdly=] [io_level=]  or  U1 stim(width, format) power ground nodes io time value ...  or  U1 logicexp(inputs, outputs) power ground nodes timing io logic: out = { a & ~b }",
    "Resistors from a to b with capacitors to the common node. l is the length in metres, n the number of sections. With .options dialect=pspice it is a gate, a flip-flop or another digital device; stim plays a list of times and values, logicexp computes expressions, pindly gives each output delays that depend on what has changed, and constraint checks setup times and the like. rom, ram and the logic arrays pland and so on take their contents from data=x$...$ or file=, adc and dac convert voltages, nbtg and pbtg join two nodes, and fstim plays a file. Its pins may be on analog nodes.",
    "U${1} ${a} ${b} 0 ${model} l=${1m}",
    3,
    "urc ugate utgate ueff ugff udly urom uram urwm upld uadc udac ubtg uio",
    "l n mntymxdly io_level data file",
  ],
  [
    "x",
    "Subcircuit",
    "X1 nodes name [parameter=value]",
    "Puts a .subckt into the circuit. Its node out is then x1.out.",
    "X${1} ${in} ${out} ${name}",
    null,
    "",
    "",
  ],
  [
    "a",
    "Digital part, bridge or block",
    "A1 ports model",
    "Lists of nodes stand in square brackets, ~ inverts a digital node, null leaves a port open.",
    "A${1} [${in}] ${out} ${model}",
    null,
    "d_buffer d_inverter d_and d_nand d_or d_nor d_xor d_xnor d_tristate d_dff d_dlatch d_source adc_bridge dac_bridge gain summer limit s_xfer",
    "",
  ],
  [
    "n",
    "Verilog-A model or Verilog module",
    "N1 nodes model [name=value ...]",
    "A part written in Verilog-A, digital Verilog, SystemVerilog, or with analog and digital parts together, in a file that .hdl reads. Its parameters are those of the module. A test bench without ports has no nodes. A module with digital ports takes one node for each bit, the highest first, and vhigh and vlow for its levels. A wreal port has a real number: vdelta is the change of a voltage that an input hears of, 1 mV if not given.",
    "N${1} ${a} ${b} ${model}",
    null,
    "",
    "m temp dtemp vhigh vlow vdelta",
  ],
];

const list = (text: string) => text.split(" ").filter(Boolean);

export const ELEMENTS: readonly ElementReference[] = ROWS.map(
  ([letter, title, syntax, summary, template, nodes, models, parameters]) => ({
    ...{ letter, title, syntax, summary, template, nodes },
    models: list(models),
    parameters: list(parameters),
  }),
);

const BY_LETTER = new Map(ELEMENTS.map((element) => [element.letter, element]));

/** Finds an element by its name, such as `R1`. */
export function findElement(name: string): ElementReference | undefined {
  return BY_LETTER.get(name.charAt(0).toLowerCase());
}

/** The waveforms of `V` and `I`: name, arguments, meaning. */
export const WAVEFORMS: [name: string, syntax: string, summary: string][] = [
  ["pulse", "pulse(v1 v2 delay rise fall width period count)", "Pulses, without an end unless there is a count"],
  ["sin", "sin(offset amplitude frequency delay damping phase)", "A damped sine; the phase is in degrees"],
  ["exp", "exp(v1 v2 delay1 tau1 delay2 tau2)", "Exponential edges"],
  ["pwl", "pwl(t1 v1 t2 v2 ...) [r=] [td=]", "Straight lines between points"],
  ["sffm", "sffm(offset amplitude carrier index signal)", "Frequency modulation"],
  ["am", "am(offset modulation_offset modulation signal carrier)", "Amplitude modulation"],
  [
    "vmrf",
    "vmrf(amp= freq= phase= mod=qpsk|bpsk filter=none|cos|rcos|gauss filcoef= rate= bitstream=...b|...h|prbs7|prbs9|prbs11|prbs15 td=)",
    "A carrier with digital modulation; the rate is in bits per second",
  ],
  ["trnoise", "trnoise(deviation step exponent size)", "Noise with a new value every step"],
  ["trrandom", "trrandom(type step delay p1 p2)", "A random value held for a step"],
  ["external", "external [rser=]", "A value that a program with Ohmic as a library sets"],
];

/** Other words among the arguments of `V` and `I`. */
export const SOURCE_WORDS: [name: string, syntax: string, summary: string][] = [
  ["dc", "dc value", "The value at DC"],
  ["ac", "ac magnitude [phase]", "The small signal for .ac and .noise"],
  ["portnum", "portnum n [z0 ohms]", "Makes a voltage source a port for .sp"],
  ["z0", "z0 ohms", "The impedance of a port"],
  ["pwr", "pwr watts", "The power that a port sends in .tran"],
  ["freq", "freq hertz", "The frequency that a port sends in .tran"],
  ["distof1", "distof1 magnitude [phase]", "The first tone of .disto"],
  ["distof2", "distof2 magnitude [phase]", "The second tone of .disto"],
];
