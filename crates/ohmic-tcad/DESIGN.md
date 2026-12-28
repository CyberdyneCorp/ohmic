# Physical device simulation

A diode, a bipolar or a MOS transistor described by its doping instead of by
the parameters of a compact model: `.model name numd|nbjt|numos`, in the
format of CIDER, which ngspice contains. The equations of the semiconductor
are solved together with those of the circuit.

## Sources

No code of ngspice, CIDER or CODECS was read. What is here comes from

- the CIDER chapter of the ngspice manual, for the format;
- K. Mayaram, *CODECS: a mixed-level circuit and device simulator*,
  UCB/ERL M88/71, and D. A. Gates, *Design-oriented mixed-level circuit and
  device simulation*, UCB/ERL M93/51, for the physics and the experience with
  algorithms (their text, not the listings in their appendices);
- D. L. Scharfetter and H. K. Gummel, IEEE Trans. Electron Devices 16, 64
  (1969); D. M. Caughey and R. E. Thomas, Proc. IEEE 55, 2192 (1967);
  K. K. Thornber, J. Appl. Phys. 51, 2127 (1980); J. W. Slotboom and
  H. C. de Graaff, Solid-State Electronics 19, 857 (1976); S. Selberherr,
  *Analysis and Simulation of Semiconductor Devices* (1984);
- ngspice 47 as a black box, built with `--enable-cider`: its printed material
  parameters (`output material`), and the profiles that it writes for an
  instance with `save`. Every default value was measured in this way.

## Equations

Potential `psi`, electrons `n` and holes `p`, by Boltzmann statistics:

    div(eps grad psi) = -q (p - n + N)
    dn/dt =  div(Jn) / q - U
    dp/dt = -div(Jp) / q - U

`N` is the net doping, all of it ionised. An ohmic contact holds `n p = nie^2`
and `p - n + N = 0`.

| Effect | Flag of `models` | Formula |
| --- | --- | --- |
| Narrower gap | `bgn` | Slotboom: `dEg (F + sqrt(F^2 + 0.5))`, `F = ln(N / Nref)`, half to each band, with the net doping. It acts through `nie`. |
| Recombination by traps | `srh` | `(n p - nie^2) / (tp (n + nie) + tn (p + nie))` |
| Lifetime by doping | `conctau` | `t / (1 + Ntotal / Nref)` |
| Auger | `auger` | `(cn n + cp p) (n p - nie^2)` |
| Avalanche | `avalanche` | `a exp(-b / E) J / q` for each carrier, on every edge of the mesh where the field drives its current |
| Mobility by doping | `concmob` | Caughey-Thomas, with the total doping |
| Mobility by field | `fieldmob` | `ct`/`ar`: Caughey-Thomas. `sg`: Thornber. `ga`: `(mu + v/E r^4) / (1 + r^4)`, `r = E mu / vwarm` |

ngspice uses the electron mobility of majority carriers and the hole mobility
of minority carriers in the whole of a one-dimensional diode, of whatever type
(measured). This is done here as well, because otherwise no comparison would
hold; a card that sets one of the other two gets a warning. A card without a
carrier is for majority electrons, and `vsat` and `vwarm` hold for a carrier in
both roles (measured, too).

## Mesh and discretisation

The cards give the lines of a rectangular mesh; one dimension is a row of
nodes. Each node has a box that ends half way to its neighbours. Poisson and
continuity are integrated over it, with the flux of Scharfetter and Gummel
between nodes and everything else taken at the node. In two dimensions the
boxes are rectangles, the fluxes the same along each edge, and what belongs to
an insulator has only a potential.

## Connection with the engine

The engine solves `f(x) + dq(x)/dt = 0`, and only the engine integrates. There
were two ways to add the unknowns inside a device:

1. **Inside of the circuit equations.** Every inner node adds `psi`, `n` and
   `p` to `x`. `.ac`, `.pz` and `.tran` are then exact without further work: the
   derivatives of the device are entries of the common matrix. The sparse
   factorisation eliminates a chain of nodes first, with no fill outside of the
   3 x 3 blocks, so this costs the same as doing that in the device.
2. **Inside of the device**, solved by an inner Newton iteration, of which the
   circuit only sees the condensed current and conductance. In time the device
   would need the integration formula of the engine to solve its continuity
   equations, and `.ac` would need a complex solution for each frequency.

The first one is used, since the second breaks the rule about integration. But
Newton iteration from a poor guess does not converge on these equations, as
both theses report, and their remedy is the second one for DC. So at rest
the device does both: it solves its own equations at the present terminal
voltages first, in steps from equilibrium if necessary, and then gives the
engine its equations linearised about *that* solution, with the first-order
correction back to `x` that every limiting device makes. The next iterate of
the engine is then the best linear guess for the inner unknowns, and the
iteration on the circuit is that of a device with only terminals. During a time
step the device is evaluated where the engine is, which is close already.

- The unknowns are of the kind that has no shunt and no pins (a branch), and
  no result shows them. Carriers are in units of 1e16 cm^-3.
- Continuity rows are in amperes and coulombs, so that charge is conserved to
  rounding. The Poisson row is divided by `eps / h` and is in volts.
- The current into the terminals is the sum of the electron, hole and
  displacement currents through *one* edge of the mesh. It is the same through
  every edge. The edge with the fewest carriers has the least rounding.
- Under `uic` the starting charges are those of the static solution at the
  given terminal voltages.

Costs for `N` mesh lines: `3 (N - 2)` unknowns, about 27 matrix entries for each
line. A diode with 201 lines takes about as much time for an iteration as a
circuit of 600 nodes. In two dimensions with 1000 nodes the factors fill in like
those of any plane mesh, and the ordering of the sparse solver decides.

## Start and failure

The device finds its equilibrium when its temperature is set: `psi` from
charge neutrality, then Newton on Poisson alone. At rest it then looks for a
static solution, in this order:

1. Newton from the present unknowns, at the present voltage.
2. The same with the present *current* given and the voltage unknown. At an
   avalanche breakdown one voltage has many currents, or none at all, and only
   the circuit decides.
3. From equilibrium, by steps of the voltage that shrink on failure and grow on
   success. Each starts from the linear answer to the step, without which Newton
   does not converge even for 0.1 V. Where no step of the voltage is short
   enough, the steps go on in the current, by factors. With much avalanche the
   voltage can fall again while the current grows. The steps shorten there, so
   that of several states with one voltage the one with the least current is
   found.

A solution may have at most twice the current that the last one and its
conductance predict. Otherwise the steps end before, the device says that it is
limited, and the engine goes on from there. Without this rule a diode behind a
resistor moves to and fro between far too much current and none. Three state
values keep the voltage, the current and the conductance for it. The state of a
device alone, for terminal currents, may start with other values; the engine
repeats the evaluation until nothing is limited.

During a time step the device is evaluated at the unknowns of the engine, with
negative concentrations set to zero.

Results contain no inner unknowns, so quantities such as `@d1[gd]` are found by
solving again at the voltage of the row. That is right at rest only, and they
have no value in `.tran`.

## Cards

All cards are recognised, with the abbreviations of CIDER. "Later" means an
error that names the card or parameter, never silence.

| Card | One dimension, now | Later |
| --- | --- | --- |
| `x.mesh` | `location`, `width`, `node`, `number` | `ratio`, `h.start`, `h.end`, `h.max` (round 2) |
| `y.mesh`, `electrode`, `contact`, `boundary`, `interface` | error | round 3 |
| `domain`, `region` | one material over the whole mesh, any number of cards | several materials (round 3) |
| `material` | `silicon`, `polysilicon`, `gaas` and all constants | insulators (round 3) |
| `doping` | `uniform`, `linear`, `gaussian`, `exponential`, `n.type`, `p.type`, `concentration`, `x.low`, `x.high`, `location`, `char.length`, `domains` | `erfc`, files of SUPREM-3 (round 5), `y.*`, `lat.*` (round 3) |
| `mobility` | `concmodel` `ct`, `ar`, `uf`, `ga`; `fieldmodel` all; the constants | `concmodel=sg`, `init` (round 2), surface constants (round 4) |
| `models` | `bgn`, `srh`, `conctau`, `auger`, `avalanche`, `concmob`, `fieldmob` | `tempmob` (round 2), `surfmob`, `transmob`, `matchmob` (round 4) |
| `method` | `ac.analysis`, `itlim` (at least 20); `devtol`, `frequency` accepted with a warning | `onecarrier` (round 4) |
| `options` | `defa`, `resistor`, `diode`, `tnom` | `base.*`, `bipolar` (round 2), `defw`, `defl`, the other types (round 3), `ic.file`, `unique` (round 5) |
| `output` | flags for files and statistics accepted with a warning | the files (round 5) |
| `comment`, `*`, `$`, `#`, `title`, `end` | done | |

## The examples of ngspice

`examples/cider`, 57 decks:

| Needs | Decks | Round |
| --- | --- | --- |
| `numd` level 1 | `diode/diode`, `diode/diotran`, `resistor/sires`, `resistor/gaasres`, `serial/dbridge` | 1 |
| `nbjt` level 1 | `bjt/` and `serial/` `astable`, `colposc`, `invchain`, `meclgate`, `rtlinv`, `vco`; `bjt/pz`, `bjt/pz1` | 2 |
| `numd` level 2 | `diode/pd1`, `diode/pindiode`, `serial/recovery` | 3 |
| `nbjt` level 2 | `bjt/ecp`, `jfet/jfet`, `serial/pullup` | 3 |
| `numos` | `mos/`, `serial/` and `cider-gnuplot/` decks, `surfmob/cd4007n_200402idvg`, `surfmob/cdxy`, `parallel/ringosc.2u` | 4 |
| all three | `bicmos/`, `parallel/`, `surfmob/Tbicmp*` | 4 |

## Rounds

The first is done; the others are not begun.

1. The diode in one dimension. Tests: built-in voltage, depletion width and
   capacitance of a step junction; ideal current of a long and of a short
   diode; a resistor; finer meshes converge with order 2; terminal currents
   cancel and charge is conserved; derivatives against finite differences; the
   five examples against ngspice.
2. The transistor in one dimension: the base contact of CIDER, which supplies
   majority carriers at one node through a resistance; graded meshes; the
   Scharfetter-Gummel mobility and the `init` sets; temperature of mobility.
   Tests: Gummel numbers of a uniform base; the 14 decks, `.pz` included.
3. Two dimensions: rectangles, electrodes, insulators, contacts with a work
   function. Tests: every test of round 1 on a mesh with two rows gives the
   same numbers; a parallel-plate and an MOS capacitor; the six decks.
4. MOS transistors: surface layers, mobility by the normal field, one-carrier
   solutions. Tests: threshold voltage and square law of a long channel; the
   decks with `numos` against ngspice.
5. Files: output of profiles, initial states, doping from process simulation,
   and a view of the inside of a device in the web simulator.
