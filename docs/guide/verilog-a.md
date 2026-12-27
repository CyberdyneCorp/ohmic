# Compiled Verilog-A models

Ohmic can use device models written in Verilog-A, once OpenVAF has compiled them to `.osdi` files. The
interface is OSDI, in version 0.3 or 0.4. This part is new. It is tested with small models written for
that purpose, which ngspice loads with the same results, but not yet with files made by OpenVAF.

## Safety

**An `.osdi` file is a program.** It is native code that runs with your rights: it can read, change and
delete whatever you can. Ohmic checks that a file has the expected form, but that does not protect
against harmful or faulty code, and a faulty model can crash Ohmic.

- Load only files that you compiled yourself, or whose origin you trust.
- A netlist, or a file it includes, can name such a file. With this feature on, read netlists from
  others before you open them. `ohmic check` and `ohmic tui` load the files too.
- Ohmic loads only files that a netlist names. It does not search folders for them.

For this reason the feature is off unless you build it in. Without it, `.osdi` is an error:

```text
cargo build --release -p ohmic-cli --features osdi
```

## Use

```text
Resistor from Verilog-A
.osdi "models/my_resistor.osdi"
.model fast my_resistor r=1k
V1 in 0 1
N1 in 0 fast r=2k
.op
.end
```

- `.osdi file ...` loads files. `.pre_osdi` means the same. A relative path starts at the file that
  contains the line. As with `.include`, an `.if` around the line has no effect.
- `.model name module` sets parameters of the module called `module`.
- `N1 nodes model [name=value ...]` places one. Terminals left out at the end are not connected.
- Names are not case-sensitive. A list is written `name=(1,2,3)`, a text in double quotes.
- `m` is the multiplier, called `$mfactor` in Verilog-A. `temp` and `dtemp` set the temperature of one
  element. A parameter of the module with one of these names goes first. The `m` of a subcircuit always
  multiplies the elements inside, whatever `m` means in the module.
- A parameter of an element can also stand in `.model`, where it is the default.
- Internal nodes are named `v(n1#node)`, and internal currents `i(n1#flow(branch))`.

Every analysis works, noise included. Text from `$strobe` and `$display` is shown once at the end,
however often the model prints it. `$warning` and `$error` become warnings.

## Limits

| Subject | What happens |
| --- | --- |
| `$bound_step` | Has no effect, with a warning |
| `$finish`, `$stop` | Have no effect, with a warning |
| `$fatal` during a simulation | The analysis fails, with a warning that names the element |
| Noise from a table over frequency | `.noise` fails and names the source |
| `$limit` with a function other than `pnjlim`, `fetlim`, `limvds`, `limitlog` | The file is refused |
| Parameters that are lists of texts | Error |
| A value that adds or removes internal nodes, in a sweep of a device parameter | Error. Set it in the netlist |
| A model that joins two of its terminals | They stay apart, with a warning. ngspice says nothing |
| Operating-point variables | Read internally, but no statement prints them yet |
| Windows | Untested |
