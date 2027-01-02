/** The dot statements that Ohmic reads, from `docs/guide`. */

export type CommandGroup = "Analyses" | "Results" | "Definitions" | "Files" | "Settings";

export interface CommandReference {
  /** Without the dot. */
  name: string;
  aliases: string[];
  group: CommandGroup;
  syntax: string;
  summary: string;
  /** What completion inserts, in the template language of CodeMirror. */
  template: string;
}

type Row = [names: string, syntax: string, summary: string, template: string];

const ANALYSES: Row[] = [
  ["op", ".op", "Computes the operating point.", ".op"],
  [
    "dc",
    ".dc V1 start stop step [V2 start stop step]",
    "Operating points over the value of a source, a resistor or temp. The first sweep varies fastest.",
    ".dc ${V1} ${0} ${5} ${0.1}",
  ],
  [
    "tran",
    ".tran step stop [start [max_step]] [uic]",
    "Waveforms over time. The simulator chooses its time steps, never longer than max_step. With uic it starts from the ic= values.",
    ".tran ${1u} ${1m}",
  ],
  [
    "ac",
    ".ac dec|oct|lin points start stop",
    "Small-signal response over frequency. Sources take part with their ac value.",
    ".ac dec ${20} ${10} ${1meg}",
  ],
  [
    "noise",
    ".noise v(out[,ref]) V1 dec|oct|lin points start stop [every]",
    "Noise density at the output, and referred to the source V1. A last 1 adds the part of each element.",
    ".noise v(${out}) ${V1} dec ${20} ${10} ${1meg}",
  ],
  [
    "tf",
    ".tf v(out[,ref])|i(V2) V1",
    "Gain from the source V1 to the output at DC, with input and output resistance.",
    ".tf v(${out}) ${V1}",
  ],
  [
    "sens",
    ".sens v(out[,ref])|i(V1) [ac dec|oct|lin points start stop]",
    "Derivative of the output by every parameter, at DC or over frequency.",
    ".sens v(${out})",
  ],
  [
    "pz",
    ".pz in in_ref out out_ref cur|vol pol|zer|pz",
    "Poles, zeros or both, in radians per second.",
    ".pz ${in} 0 ${out} 0 vol pz",
  ],
  [
    "sp",
    ".sp dec|oct|lin points start stop [1]",
    "S, Y and Z parameters between the sources with portnum. A last 1 adds noise.",
    ".sp dec ${20} ${1meg} ${1g}",
  ],
  [
    "disto",
    ".disto dec|oct|lin points start stop [f2/f1]",
    "Harmonics of one small tone, or the products of two. The tones are distof1 and distof2 of a source.",
    ".disto dec ${10} ${1k} ${1meg}",
  ],
  [
    "stb",
    ".stb V1 dec|oct|lin points start stop",
    "The gain of a feedback loop that passes through the voltage source V1, which may be 0 V, with its phase and gain margin.",
    ".stb ${V1} dec ${20} ${1} ${100meg}",
  ],
  [
    "pss",
    ".pss frequency settling_time node points harmonics [iterations [tolerance]] [uic]",
    "The steady state over one period, by shooting. In an oscillator the frequency is a first guess.",
    ".pss ${1k} ${0} ${out} 200 10",
  ],
  [
    "hb",
    ".hb f1 harmonics [points [iterations]] [f2=] [harmonics2=] [order=] [osc=node]",
    "The steady state by harmonic balance, for one tone, two tones, or an oscillator with osc.",
    ".hb ${1k} ${10}",
  ],
  [
    "pnoise",
    ".pnoise v(out[,ref]) [V1] dec|oct|lin points start stop fund= [settle=] [points=] [iterations=] [tolerance=] [harmonic=] [input=] [osc=node] [uic]  or, by harmonic balance, fund= harmonics= [osc=node] [f2=] [harmonics2=] [order=] [points=] [iterations=] [harmonic=] [harmonic2=] [input=] [input2=]",
    "Noise around a periodic steady state, folded from all harmonics or from the products of two tones, or the phase noise of an oscillator with osc.",
    ".pnoise v(${out}) dec ${10} ${1k} ${1meg} fund=${1meg}",
  ],
  [
    "pac",
    ".pac dec|oct|lin points start stop fund= harmonics= [harmonic=] [input=] [points=] [iterations=] [f2=] [harmonics2=] [order=] [harmonic2=] [input2=]",
    "Small signals around a periodic steady state: what the ac values of the sources, next to the harmonic given by input, become next to that given by harmonic. This is the gain of a mixer over the frequency.",
    ".pac dec ${10} ${1k} ${1meg} fund=${10meg} harmonics=${10} input=${1}",
  ],
  [
    "pxf",
    ".pxf v(out[,ref]) dec|oct|lin points start stop fund= harmonics= [harmonic=] [input=] [points=] [iterations=] [f2=] [harmonics2=] [order=] [harmonic2=] [input2=]",
    "How much of every source reaches an output around a periodic steady state, such as the ripple of a supply beside a carrier.",
    ".pxf v(${out}) dec ${10} ${1k} ${1meg} fund=${10meg} harmonics=${10} harmonic=${1} input=${0}",
  ],
  [
    "loadpull",
    ".loadpull load [source] polar|rect points start stop points start stop fund= [f2=] [level2=dB] [harmonics2=] [order=] [pull=load|source] [harmonics=] [points=] [iterations=] [gamma2=(mag,deg)] [gammah=(mag,deg)] [gamma0=(mag,deg)] [tuner=file] [other=(mag,deg)] [supply=(source,...)] [search=]",
    "Output power, gain and efficiency by the reflection coefficient at a port with portnum, and the best impedances. With f2 also the products of two tones. files=(file,...) in place of the grid takes the positions of a measured tuner.",
    ".loadpull ${V2} ${V1} polar 10 0 0.9 24 0 345 fund=${1g}",
  ],
  [
    "env",
    ".env tones=f1 [f2] nharms=n1 [n2] env_step= env_stop= [intmodmax=] [points=] [iterations=] [harmonic=] [harmonic2=] [from=] [window=hann|rect] [out=node|(node,ref)] [load=] [channel=] [spacing=] [signal=source] [ref=node rate=]",
    "How the harmonics of a carrier with a slow signal change, by harmonic balance. With out also the power, that of the neighbouring channels and the error of the symbols.",
    ".env tones=${1g} nharms=${7} env_step=${25n} env_stop=${10u} out=${out}",
  ],
  [
    "step",
    ".step [dec|oct] param name start stop increment|points  or  param name list values",
    "Repeats all analyses for several values of a parameter, a source, R, C, L or temp.",
    ".step param ${name} ${1k} ${5k} ${1k}",
  ],
];

const RESULTS: Row[] = [
  [
    "meas measure",
    ".meas analysis name max|min|pp|avg|rms|integ|find|when|deriv|trig|param ...",
    "Takes a number from the results, such as a peak, a delay or a value at a point.",
    ".meas ${tran} ${name} ${max} v(${out})",
  ],
  [
    "four",
    ".four frequency v(out) ...",
    "Mean value, first nine harmonics and total harmonic distortion of the last period of .tran.",
    ".four ${1k} v(${out})",
  ],
  [
    "losses",
    ".losses [from=time] [to=time]",
    "What every device loses as heat in .op and .tran, with sums of subcircuits and a balance. Read it with .meas losses name find loss(m1).",
    ".losses",
  ],
  [
    "ratings",
    ".ratings [derate=share]",
    "How much of its ratings every device uses at most, and whether it is more than the share. Read it with .meas ratings name find use(m1).",
    ".ratings derate=${0.8}",
  ],
  ["save", ".save v(out) i(V1) ...", "Marks these signals as the wanted ones, in every analysis.", ".save v(${out})"],
  [
    "print",
    ".print analysis v(out) ...",
    "Marks signals of one analysis as the wanted ones. Also vm, vdb, vp, vr and vi of complex values, and expressions such as db(v(a)/v(b)), @m1[gm]*2 or name=par('2*v(a)').",
    ".print ${tran} v(${out})",
  ],
  ["plot", ".plot analysis v(out) ...", "The same as .print.", ".plot ${tran} v(${out})"],
  [
    "probe",
    ".probe alli i(r1) i(m1,g) vd(m1:d:s) p(x1) ...",
    "Adds currents into terminals, voltages between them and powers to the results.",
    ".probe i(${r1})",
  ],
];

const DEFINITIONS: Row[] = [
  [
    "param params parameters",
    ".param r=1k c={2*r}",
    "Defines parameters, in any order. They work in braces or single quotes.",
    ".param ${name}=${1k}",
  ],
  ["csparam", ".csparam x={r*2}", "A parameter that scripts see as a vector too.", ".csparam ${name}={${1}}"],
  ["func", ".func f(x)={x*x}", "Defines a function for expressions.", ".func ${f}(${x})={${x*x}}"],
  [
    "model",
    ".model name type (parameter=value ...)",
    "Defines a device model. Its type fits the element: d, npn, nmos, njf, sw and so on.",
    ".model ${name} ${type}(${})",
  ],
  [
    "soa",
    ".soa model dc|length volts,amperes volts,amperes ...",
    "The safe operating area of a diode or transistor, for ever or for a pulse of this length. It counts with .ratings or .option warn=1.",
    ".soa ${model} dc ${1,30} ${40,0.3}",
  ],
  [
    "subckt macro",
    ".subckt name ports [parameter=default] ... .ends",
    "Starts a subcircuit, which X1 nodes name puts into the circuit.",
    ".subckt ${name} ${in} ${out}\n${}\n.ends",
  ],
  ["ends eom", ".ends [name]", "Ends a subcircuit.", ".ends"],
  ["if", ".if (condition) ... .elseif ... .else ... .endif", "Reads lines only if the condition holds.", ".if (${condition})\n${}\n.endif"],
  ["elseif", ".elseif (condition)", "Another branch of .if.", ".elseif (${condition})"],
  ["else", ".else", "The last branch of .if.", ".else"],
  ["endif", ".endif", "Ends an .if.", ".endif"],
];

const FILES: Row[] = [
  [
    "include inc incl",
    ".include file",
    "Inserts a file. In the simulator of the page it must be one of the tabs, named by its path.",
    ".include ${file}",
  ],
  [
    "lib",
    ".lib file section",
    "Inserts the part of a file between .lib section and .endl.",
    ".lib ${file} ${section}",
  ],
  [
    "hdl",
    ".hdl file [define=NAME=value ...]",
    "Reads models in Verilog-A, which may wait for events such as cross and timer, digital modules from a file that ends in .v, or in .sv for SystemVerilog, or modules with analog and digital parts from one that ends in .vams, for N elements. In the simulator of the page the file must be one of the tabs.",
    ".hdl ${file}",
  ],
  [
    "osdi pre_osdi",
    ".osdi file.osdi ...",
    "Reads the Verilog-A source file.va of a compiled model, beside it or in a folder verilog-a of the design kit, if the netlist uses the model. The compiled file is never loaded. In the simulator of the page the source must be one of the tabs.",
    ".osdi ${file}",
  ],
  [
    "parasitics",
    ".parasitics file [instance=name] [corner=min|typ|max]",
    "Lays the resistors and capacitors of a layout, from a DSPF or SPEF file, on the nets of the netlist, or on those of one instance. corner chooses one of three values in SPEF. In the simulator of the page the file must be one of the tabs.",
    ".parasitics ${file}",
  ],
  ["endl", ".endl [section]", "Ends a library section.", ".endl"],
  ["end", ".end", "Ends the netlist. Later statements are not read.", ".end"],
];

const SETTINGS: Row[] = [
  [
    "options option opt",
    ".options name=value ...",
    "Tolerances, iteration limits, integration method and temperatures.",
    ".options ${reltol}=${1e-4}",
  ],
  ["temp", ".temp celsius", "The circuit temperature in degrees Celsius. It is 27 without this. A list has no effect in ngspice.", ".temp ${27}"],
  ["ic", ".ic v(a)=1 ...", "Voltages held while a transient finds its starting point.", ".ic v(${a})=${0}"],
  ["nodeset", ".nodeset v(a)=1 ...", "First guesses for the operating point.", ".nodeset v(${a})=${0}"],
  ["global", ".global node ...", "Nodes that are the same inside every subcircuit.", ".global ${vdd}"],
  ["title", ".title text", "Replaces the title from the first line.", ".title ${text}"],
];

const GROUPS: [CommandGroup, Row[]][] = [
  ["Analyses", ANALYSES],
  ["Results", RESULTS],
  ["Definitions", DEFINITIONS],
  ["Files", FILES],
  ["Settings", SETTINGS],
];

export const COMMANDS: readonly CommandReference[] = GROUPS.flatMap(([group, rows]) =>
  rows.map(([names, syntax, summary, template]) => {
    const [name = "", ...aliases] = names.split(" ");
    return { name, aliases, group, syntax, summary, template };
  }),
);

/** What only netlists of HSPICE have, or this page cannot do. Completion does not offer these. */
export const ELSEWHERE: readonly CommandReference[] = (
  [
    [
      "data",
      ".data table parameter ... value ... .enddata",
      "HSPICE: rows of parameter values, for .tran 1n 1u sweep data=table.",
      "",
    ],
    ["enddata", ".enddata", "Ends a .data table.", ""],
    ["alter", ".alter [title]", "HSPICE: runs the netlist again with the statements that follow in its place.", ""],
    ["del", ".del lib file section", "HSPICE: takes back a .lib of the netlist, inside .alter.", ""],
    ["control", ".control ... .endc", "A script. Only the command line program runs scripts, not this page.", ""],
    ["endc", ".endc", "Ends a .control script.", ""],
  ] satisfies Row[]
).map(([names = "", syntax = "", summary = "", template = ""]) => {
  const [name = "", ...aliases] = names.split(" ");
  return { name, aliases, group: "Files", syntax, summary, template };
});

const BY_NAME = new Map(
  [...COMMANDS, ...ELSEWHERE].flatMap((command) =>
    [command.name, ...command.aliases].map((name) => [name, command] as const),
  ),
);

/** Finds a statement by its name or another name for it, without the dot. */
export function findCommand(name: string): CommandReference | undefined {
  return BY_NAME.get(name.toLowerCase());
}

/** Statements that are read and only cause a warning. */
export const WITHOUT_EFFECT = new Set(["width", "backanno", "wave"]);

export const ANALYSIS_NAMES = ANALYSES.map(([name]) => name).filter((name) => name !== "step");

/** The options with an effect: name, default, meaning. */
export const OPTIONS: [name: string, initial: string, summary: string][] = [
  ["reltol", "1e-3", "Relative tolerance of voltages and currents"],
  ["vntol", "1u", "Absolute tolerance of voltages"],
  ["abstol", "1p", "Absolute tolerance of currents"],
  ["chgtol", "1e-14", "Absolute tolerance of charges"],
  ["trtol", "7", "How far the error of a time step may exceed the tolerance"],
  ["gmin", "1e-12", "Conductance across every junction"],
  ["itl1", "100", "Iterations for an operating point"],
  ["itl2", "100", "Iterations for a point of a DC sweep"],
  ["itl4", "100", "Iterations for a time step"],
  ["method", "trap", "Integration method: trap or gear"],
  ["xmu", "0.5", "Weight of the last rate of change in the trapezoidal rule; less damps ringing"],
  ["interp", "0", "Results of .tran at the even times of its step"],
  ["bypass", "1", "Leaves out transistors at rest in .tran of large circuits; 0 evaluates all each time"],
  ["autostop", "0", "Ends .tran once every .meas tran has its value"],
  ["savecurrents", "0", "Adds the currents of all devices to the results, such as @m1[id]"],
  ["warn", "0", "Reports devices that leave the ratings of their models"],
  ["maxwarns", "5", "Reports of each rating in one analysis"],
  ["maxord", "2", "Highest order of integration, 1 or 2"],
  ["moscharge", "meyer", "Gate charge of MESFETs and MOS levels 1 to 3, 6 and 9: meyer or conserving"],
  ["scale", "1", "Factor on the sizes of transistors, resistors, capacitors and diodes"],
  ["temp", "27", "Circuit temperature in degrees Celsius"],
  ["tnom", "27", "Temperature at which model parameters hold"],
  ["wnflag", "0", "With 1, the bin of a BSIM4 transistor follows from w/nf"],
  ["rcfreq", "0", "Removes resistors and capacitors that hardly matter up to this frequency in hertz; none at 0"],
  ["rcerror", "0.05", "The error that rcfreq may cause, over the admittance of the wires"],
  ["rshunt", "0", "A resistor in ohms from every node to ground; none at 0"],
  ["cshunt", "0", "A capacitor in farads from every node to ground"],
  ["rseries", "0", "A resistor in ohms in series with every inductor"],
  ["defw", "1e-4", "Width of MOSFETs that give none, except for the BSIM models"],
  ["defl", "1e-4", "Length of those MOSFETs"],
  ["defad", "0", "Drain area of those MOSFETs"],
  ["defas", "0", "Source area of those MOSFETs"],
  ["seed", "1", "What random values start from: a whole number"],
  ["dialect", "ngspice", "The language of the netlist: ngspice, ngspice-hs, hspice, pspice or ltspice"],
];
