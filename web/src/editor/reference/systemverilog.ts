/** What the language for designs of SystemVerilog has beside Verilog, for files that end in `.sv` or `.svh`. */

/** Where something can stand: outside of modules, in a module, among statements, or in an expression. */
export type Level = "file" | "module" | "statement" | "expression";

export interface LanguageReference {
  /** All words that this entry explains. The first one is its title. */
  words: string[];
  level: Level;
  syntax: string;
  summary: string;
  /** What completion inserts, with a place such as `${name}` for each thing to fill in. */
  template: string;
}

type Row = [words: string, syntax: string, summary: string, template: string];

const FILE: Row[] = [
  [
    "package endpackage",
    "package name; ... endpackage",
    "Constants, types, functions and tasks that several modules share. A package stands before its use.",
    "package ${name};\n    ${localparam int SIZE = 8;}\nendpackage",
  ],
  [
    "interface endinterface",
    "interface name(ports); ... endinterface",
    "Signals that belong together, with their functions and processes. Modules get all of them by one port.",
    "interface ${name}(input logic ${clk});\n    ${logic valid;}\nendinterface",
  ],
  [
    "program endprogram",
    "program name(ports); ... endprogram",
    "A test bench whose processes run when the design has settled. The simulation ends when all of its initial blocks have ended.",
    "program ${name}(input logic ${clk});\n    initial begin\n        ${@(posedge clk);}\n    end\nendprogram",
  ],
];

const MODULE: Row[] = [
  [
    "import",
    "import package::name;  or  import package::*;",
    "Makes names of a package known here. Without it, write package::name.",
    "import ${shared}::*;",
  ],
  [
    "typedef",
    "typedef type name;",
    "Gives a type a name.",
    "typedef logic [${7}:0] ${name};",
  ],
  [
    "enum",
    "typedef enum logic [n:0] {A, B, C} name;",
    "A type with named values, which count up from 0 unless they are given. A variable has first(), last(), next(), prev(), num() and name().",
    "typedef enum logic [${1}:0] {${IDLE, BUSY}} ${name};",
  ],
  [
    "struct packed",
    "typedef struct packed { type member; ... } name;",
    "Several values in one variable, read as variable.member. With packed, it is also one vector with the first member on top.",
    "typedef struct packed {\n    logic ${valid};\n    logic [${7}:0] ${data};\n} ${name};",
  ],
  [
    "union",
    "typedef union packed { type member; ... } name;",
    "One value that can be read in several ways. The members of a packed union have the same size.",
    "typedef union packed {\n    logic [${15}:0] ${whole};\n    logic [${1}:0][${7}:0] ${bytes};\n} ${name};",
  ],
  [
    "always_ff",
    "always_ff @(posedge clk) statement",
    "Flip-flops. No other process can set the variables that it sets.",
    "always_ff @(posedge ${clk})\n    ${q} <= ${d};",
  ],
  [
    "always_comb",
    "always_comb statement",
    "Logic without a memory. It follows everything that it reads, and also runs once at the start. A variable that keeps its value in some branch gives a warning.",
    "always_comb\n    ${y} = ${a};",
  ],
  [
    "always_latch",
    "always_latch if (enable) variable = value;",
    "A latch: it follows while enable is 1 and holds its value otherwise.",
    "always_latch\n    if (${enable}) ${q} = ${d};",
  ],
  [
    "final",
    "final statement",
    "Runs once when the simulation ends, and cannot wait.",
    'final $display("${count}: %0d", ${count});',
  ],
  [
    "modport",
    "modport name(input signals, output signals);",
    "What one side of an interface can do with its signals. A port of the type interface.name is limited to it.",
    "modport ${sink}(input ${valid}, ${data});",
  ],
  [
    "clocking endclocking",
    "default clocking name @(posedge clk); input a; output b; endclocking",
    "Looks at its inputs just before a clock and drives its outputs behind it: name.b <= value. With default, ##n waits for n clocks.",
    "default clocking ${cb} @(posedge ${clk});\n    input ${ready};\n    output ${valid};\nendclocking",
  ],
  [
    "property endproperty",
    "property name(arguments); a |-> ##[1:3] b; endproperty",
    "A rule over several clocks for assert property. |-> means that the right side has to follow, and |=> one clock later. disable iff (reset) turns it off.",
    "property ${name};\n    ${request} |-> ##[${1}:${3}] ${grant};\nendproperty",
  ],
  [
    "cover",
    "cover property (@(posedge clk) a ##1 b);",
    "Counts how often something happens, and says so at the end.",
    "cover property (@(posedge ${clk}) ${request});",
  ],
  [
    "sequence endsequence",
    "sequence name(arguments); a ##1 b[*2]; endsequence",
    "Conditions one after the other: ##n waits for n clocks, [*n] repeats, and [->n] waits for the n-th time.",
    "sequence ${name};\n    ${request} ##${1} ${grant};\nendsequence",
  ],
];

const TYPES: Row[] = [
  [
    "logic",
    "logic [n:0] name;",
    "Bits of four states, 0, 1, x and z. A variable of this type can be set by processes or by one assign.",
    "logic [${7}:0] ${name};",
  ],
  ["bit", "bit [n:0] name;", "Bits of two states, 0 and 1. x and z become 0.", "bit [${7}:0] ${name};"],
  [
    "int byte shortint longint",
    "int name = value;",
    "Whole numbers with a sign and two states: byte has 8 bits, shortint 16, int 32 and longint 64.",
    "int ${name} = ${0};",
  ],
  [
    "string",
    'string name = "text";',
    "A text of any length, with len(), substr(first, last), toupper(), atoi() and others. $sformatf makes one from values.",
    'string ${name} = "${text}";',
  ],
  [
    "mailbox",
    "mailbox #(type) name = new();",
    "Hands values from one process to another. put() adds one, and get() waits until there is one.",
    "mailbox #(${int}) ${name} = new();",
  ],
  [
    "semaphore",
    "semaphore name = new(keys);",
    "Keys that processes share. get() waits for one, and put() gives it back.",
    "semaphore ${name} = new(${1});",
  ],
];

const STATEMENTS: Row[] = [
  [
    "unique unique0 priority",
    "unique case (value) ... endcase",
    "Tells how branches relate. With unique exactly one has to fit, with unique0 at most one, and with priority at least one. A warning says when that is not so.",
    "unique case (${value})\n    ${0}: ${y} = ${0};\n    default: ${y} = ${1};\nendcase",
  ],
  [
    "foreach",
    "foreach (array[i, j]) statement",
    "Goes through all indices of an array.",
    "foreach (${array}[${i}])\n    ${array}[${i}] = ${0};",
  ],
  [
    "do",
    "do statement while (condition);",
    "Repeats a statement as long as the condition is true, and at least once.",
    "do\n    ${n}++;\nwhile (${n} < ${10});",
  ],
  ["return", "return value;", "Leaves a function with its result, or a task.", "return ${value};"],
  [
    "assert assume",
    "assert (condition) else $error(...);  or  assert property (@(posedge clk) a |-> b);",
    "Says when something is wrong, and the run fails. With property it checks a rule at every clock, outside of processes.",
    'assert (${ready}) else $error("${text}");',
  ],
  [
    "join_none join_any",
    "fork ... join_any  or  fork ... join_none",
    "Goes on when the first part has ended, or at once. wait fork waits for the rest, and disable fork ends it.",
    "fork\n    ${count++;}\njoin_none",
  ],
  ["break", "break;", "Leaves the loop.", "break;"],
  ["continue", "continue;", "Goes on with the next round of the loop.", "continue;"],
];

const EXPRESSIONS: Row[] = [
  [
    "inside",
    "value inside {a, b, [low:high]}",
    "Whether a value is one of these, or in a range.",
    "${value} inside {${0}, [${3}:${7}]}",
  ],
  [
    "$past $rose $fell $stable $changed $sampled",
    "$past(value, clocks)",
    "In assert property: the value some clocks before, or how a value compares with the last clock.",
    "$past(${value})",
  ],
  [
    "$urandom_range",
    "$urandom_range(high, low)",
    "A random number between two others, the same in each run.",
    "$urandom_range(${9}, ${0})",
  ],
  ["$urandom", "$urandom(seed)", "A random number of 32 bits, the same in each run. A seed begins a new row of them.", "$urandom()"],
  ["$sformatf", "$sformatf(format, values)", "A text made like that of $display.", '$sformatf("${%0d}", ${value})'],
  ["$bits", "$bits(type or value)", "How many bits it has.", "$bits(${value})"],
  ["$clog2", "$clog2(n)", "The bits that n different values need: 3 for 8, and 4 for 9.", "$clog2(${n})"],
  ["$countones", "$countones(value)", "How many bits are 1.", "$countones(${value})"],
  ["$onehot $onehot0", "$onehot(value)", "Whether exactly one bit is 1; with $onehot0, at most one.", "$onehot(${value})"],
  ["$isunknown", "$isunknown(value)", "Whether any bit is x or z.", "$isunknown(${value})"],
  [
    "$size $left $right $low $high $increment $dimensions $unpacked_dimensions",
    "$size(array, dimension)",
    "The size and the bounds of an array. The dimensions count from 1, and the first is taken if none is given.",
    "$size(${array})",
  ],
];

const entries = (level: Level, rows: Row[]): LanguageReference[] =>
  rows.map(([words, syntax, summary, template]) => ({ words: words.split(" "), level, syntax, summary, template }));

export const SYSTEM_VERILOG: readonly LanguageReference[] = [
  ...entries("file", FILE),
  ...entries("module", MODULE),
  ...entries("module", TYPES),
  ...entries("statement", STATEMENTS),
  ...entries("expression", EXPRESSIONS),
];

/** Upper and lower case differ in this language. */
export const findSystemWord = (word: string): LanguageReference | undefined =>
  SYSTEM_VERILOG.find(({ words }) => words.includes(word));
