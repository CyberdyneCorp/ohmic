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
- H. C. Pao and C. T. Sah, Solid-State Electronics 9, 927 (1966), and A. S. Grove
  and D. J. Fitzgerald, Solid-State Electronics 9, 783 (1966), for the tests of
  MOS transistors and surfaces;
- D. L. Scharfetter and H. K. Gummel, IEEE Trans. Electron Devices 16, 64
  (1969); D. M. Caughey and R. E. Thomas, Proc. IEEE 55, 2192 (1967);
  K. K. Thornber, J. Appl. Phys. 51, 2127 (1980); J. W. Slotboom and
  H. C. de Graaff, Solid-State Electronics 19, 857 (1976); S. Selberherr,
  *Analysis and Simulation of Semiconductor Devices* (1984);
- V. N. Vatsa, M. H. Carpenter and D. P. Lockard, AIAA 2010-0122, for the
  integration formula between those of order 2 and 3;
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
| Avalanche | `avalanche` | `a exp(-b / E) J / q` for each carrier, on every edge of the mesh where the field drives its current; in two dimensions by [cells](#two-dimensions) |
| Mobility by doping | `concmob` | Caughey-Thomas, with the total doping; `sg`: Scharfetter-Gummel |
| Mobility by temperature | `tempmob` | Powers of `T / 300 K` for the mobilities and `vsat`, measured |
| Mobility by field | `fieldmob` | `ct`/`ar`: Caughey-Thomas. `sg`: Thornber. `ga`: `(mu + v/E r^4) / (1 + r^4)`, `r = E mu / vwarm` |

ngspice uses the electron mobility of majority carriers and the hole mobility
of minority carriers in the whole of a one-dimensional diode, of whatever type
(measured). This is done here as well, because otherwise no comparison would
hold; a card that sets one of the other two gets a warning. A card without a
carrier is for majority electrons, and `vsat` and `vwarm` hold for a carrier in
both roles (measured, too).

ngspice ignores `auger` without `srh`, and silently. Here it acts alone. An
avalanche needs carriers that the field drives: those that diffuse against the
field of a forward emitter junction gain no energy. ngspice has the same rule.

An insulator has only a potential. A contact on it is a metal 4.1 V below the
vacuum. Between two semiconductors the bands meet as `affinity` and `eg` say,
and the flux contains that step, so that no current flows at rest. ngspice leaves
it out.

The base contact of a transistor supplies majority carriers at one node through
a conductance `base.area / base.length` times their conductivity there,
`q mu c (V - phi)`, with their quasi-Fermi potential `phi`. Where a reverse
voltage has swept them out, that current would be zero for any voltage. So below
1e7 cm^-3 it fills up what is missing. Fewer do not stand out from the tolerance of the
circuit, 1e4 cm^-3: during a time step of 50 ps an empty base then stayed empty at any forward
voltage. They also hold the potential of a base whose contact lies in the depletion layer of
the collector, which otherwise hangs on less current than rounding makes. The price is a
current of up to about 1e-5 A/cm^2 in a transistor that is off with such an empty contact.

## Mesh and discretisation

The cards give the lines of a rectangular mesh; one dimension is a row of
nodes. Each node has a box that ends half way to its neighbours. Poisson and
continuity are integrated over it, with the flux of Scharfetter and Gummel
between nodes and everything else taken at the node. The places of nodes are rounded as ngspice does (a decimal is its digits times a
power of ten, and a mesh sums its steps), since this decides on which side of the
edge of a doping region a node lies, and that moves a junction by one step.

In two dimensions the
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
circuit of 600 nodes. For two dimensions see [below](#costs).

### Integration

Charges inside a device settle in less than a picosecond, far less than a time
step. The trapezoidal rule lets them swing about their final value for many
steps; in the empty base of a transistor that ends in negative concentrations,
and an astable multivibrator stood still. Gear of order 2 damps, but the
oscillators as well. So the device marks its continuity equations with
`Layout::settle_fast`, and the engine integrates these with `0.52 BDF2 + 0.48
BDF3` while the circuit stays with the trapezoidal rule. After a corner it is
BDF2. The displacement current at the contacts is an unknown of its own, with
the same formula, so that no charge is lost between the two. The price is a larger
error of a step: at the usual tolerance the charge that leaves the diode of
`doped_diode.cir` is 0.2 % too small, instead of 0.08 %; with `reltol=1e-5` both
are right within 1e-5 to 5e-5.

## Start and failure

The device finds its equilibrium when its temperature is set: `psi` from
charge neutrality, then Newton on Poisson alone. At rest it then looks for a
static solution, in this order (3 and 4 by the same steps):

1. Newton from the present unknowns, at the present voltage.
2. The same with the present *current* given and the voltage unknown. At an
   avalanche breakdown one voltage has many currents, or none at all, and only
   the circuit decides.
3. From the last static solution, which the device keeps in its state.
4. From equilibrium, by steps of the voltage that shrink on failure and grow on
   success. Each starts from the linear answer to the step, without which Newton
   does not converge even for 0.1 V. Where no step of the voltage is short
   enough, the steps go on in the current, by factors. With much avalanche the
   voltage can fall again while the current grows. The steps shorten there, so
   that of several states with one voltage the one with the least current is
   found. A forward base voltage is applied before the others: a base that the
   collector has emptied first can stay empty, which is another solution.

A contact may have at most twice the current that the last solution and its
conductances predict, and ten times more each time the circuit insists. Otherwise the steps end before, the device says that it is
limited, and the engine goes on from there. Without this rule a diode behind a
resistor moves to and fro between far too much current and none. State
values keep the voltages, currents and conductances for it. The state of a
device alone, for terminal currents, may start with other values; the engine
repeats the evaluation until nothing is limited.

During a time step the device is evaluated at the unknowns of the engine.
Concentrations may fall below zero there; only recombination takes them as zero.
A time step whose iteration has run away after 20 iterations is given up, which
halves the iterations of the oscillators.

Results contain no inner unknowns, so quantities such as `@d1[gd]` are found by
solving again at the voltage of the row. That is right at rest only, and they
have no value in `.tran`.

## Cards

All cards are recognised, with the abbreviations of CIDER. "Later" means an
error that names the card or parameter, never silence.

| Card | One dimension | Later |
| --- | --- | --- |
| `x.mesh` | `location`, `width`, `node`, `number`, `ratio`, `h.start`, `h.end`, `h.max` | |
| `y.mesh`, `electrode`, `contact`, `boundary`, `interface` | error that names `level=2` | |
| `domain`, `region` | any number, with their materials | |
| `material` | `silicon`, `polysilicon`, `gaas`, `oxide`, `nitride`, `insulator` and all constants | |
| `doping` | `uniform`, `linear`, `gaussian`, `erfc`, `exponential`, `ascii` with `infile`, `n.type`, `p.type`, the elements, `concentration`, `x.low`, `x.high`, `location`, `char.length`, `domains` | `suprem3` (round 5) |
| `mobility` | `concmodel`, `fieldmodel`, `initialize`, the constants | |
| `models` | `bgn`, `srh`, `conctau`, `auger`, `avalanche`, `concmob`, `fieldmob`, `tempmob` | |
| `method` | `ac.analysis`, `itlim` (at least 20); `devtol`, `frequency` accepted with a warning | `onecarrier` has no effect, with a warning: both carriers are always solved |
| `options` | `defa`, `resistor`, `diode`, `bipolar`, `base.depth`, `base.area`, `base.length`, `tnom` | `ic.file`, `unique` (round 5) |
| `output` | flags for files and statistics accepted with a warning | the files (round 5) |
| `comment`, `*`, `$`, `#`, `title`, `end` | done | |

Two dimensions have all of these cards, with `y.*`, `iy.*` and `lat.*`.

`save`, `print` and `ic.file` of an element give a warning: neither profiles nor
states are written or read yet. Noise is left out, with a warning, as ngspice
leaves it out.

## The examples of ngspice

`examples/cider`, 57 decks:

| Needs | Decks | Round |
| --- | --- | --- |
| `numd` level 1 | `diode/diode`, `diode/diotran`, `resistor/sires`, `resistor/gaasres`, `serial/dbridge` | 1 |
| `nbjt` level 1 | `bjt/` and `serial/` `astable`, `colposc`, `invchain`, `meclgate`, `rtlinv`, `vco`; `bjt/pz`, `bjt/pz1`, `parallel/latch`, `parallel/ppef.1d` | 2 |
| `numd` level 2 | `diode/pd1`, `diode/pindiode`, `serial/recovery` | 3 |
| `nbjt` level 2 | `bjt/ecp`, `jfet/jfet`, `serial/pullup` | 3 |
| `numos` | `mos/`, `serial/` and `cider-gnuplot/` decks, `surfmob/cd4007n_200402idvg`, `surfmob/cdxy`, `parallel/ringosc.2u` | 4 |
| all three | `bicmos/`, the rest of `parallel/`, `surfmob/Tbicmp*` | 4 |

All 21 of rounds 1 and 2 run. User time in seconds, on one core of a busy machine:

| Deck | Ohmic | ngspice 47 |
| --- | --- | --- |
| `astable`, `colposc`, `vco` | 0.26, 0.30, 0.78 | 1.21, 1.32, 2.07 |
| `invchain`, `meclgate`, `rtlinv` | 0.15, 0.45, 0.01 | 0.24, 0.50, 0.05 |
| `dbridge` (2.6 after round 1) | 1.25 | 1.8 |
| `latch` | 10.5 | 15.3 |
| `ppef.1d` | 2.3 | 0.29 |
| `pz` | 13.6 | 0.03 |

The decks of rounds 3 and 4, with the user time of the best of a few runs here and of one run of ngspice. Differences are relative to the largest value of the
curve; the largest one is mostly at a steep edge:

| Deck | Ohmic, s | ngspice 47, s | Largest difference | Median |
| --- | --- | --- | --- | --- |
| `diode/pd1`, only `.op` | 0.03 | 0.5 | 5.5e-4 with its `.tran` | |
| `diode/pindiode` | 4.8 | 124 | 3.2e-3 | 7e-5 |
| `serial/recovery` | 1.1 | 34 | 4.7e-3 | 4e-5 |
| `serial/pullup` | 2.3 | 33 | 7.3e-3 | 2.8e-3 |
| `bjt/ecp` | 8.3 | 73 | 3.8e-5 | 7e-6 |
| `jfet/jfet` | 0.7 | 5.8 | 6.2e-4 | 3e-5 |
| `mos/nmosinv`, `serial/nmosinv` | 0.7 | 2.2 | 5.0e-4 | 4e-6 |
| `mos/cmosinv` | 4.4 | 3.3 | 5.2e-4 | 1e-7 |
| `mos/charge`, `serial/charge` | 3.3 | 12.7 | 1.0e-3 | 4.7e-4 |
| `mos/bootinv` | 8.7 | 14.2 | 5.8e-2 | 5.7e-3 |
| `mos/pass`, `serial/pass`, `cider-gnuplot/*` | 0.3 | 0.4 | 0.10 | 3.6e-2 |
| `mos/ringosc` | 238 | 110 | 0.18 | 2.8e-2 |
| `parallel/ringosc.2u` | 108 | 152 | 5.9e-2 | 1.4e-3 |
| `parallel/eclinv` | 6.0 | 13.4 | 6.7e-4 | 2.6e-4 |
| `parallel/ecpal` | 2.2 | 8.3 | 1.7e-3 | 1.2e-3 |
| `parallel/ppef.2d` | 6.6 | 19 | 2.5e-3 | 8.7e-4 |
| `parallel/gmamp` | 38 | 17.7 | 7.1e-2 at 100 GHz | 1.1e-4 |
| `parallel/cmosamp` | 193 | 114 | 1.1e-2 | 1.1e-3 |
| `parallel/clkfeed` | 119 | 151 | 0.75 at one edge | 1e-5 |
| `parallel/bicmpu` | 57 | 56 | 1.1e-2 | 2.7e-3 |
| `parallel/bicmpd` | 94 | 92 | 4.7e-2 | 3e-5 |
| `bicmos/bicmpd` | 60 | 595 | 7.3e-2 | 2e-6 |
| `surfmob/Tbicmpu1` | 17 | 68 | 1.1e-2 | 2.6e-3 |
| `surfmob/Tbicmpd1` | 10 | 17 | 1.9e-2 | 1.0e-2 |
| `surfmob/Tbicmpu1xy` | 25 | 118 | 1.1e-2 | 2.6e-3 |
| `surfmob/Tbicmpd1xy` | 2.9 | 35 | 3.6e-2 | 5.2e-3 |
| `surfmob/cdxy`, three points | 0.9 | 24 | 2.0e-4 | |
| `surfmob/cd4007n_200402idvg`, three points | 1.3 | 41 | 4.2e-4 | |

The MOS decks ask for `onecarrier`. ngspice then solves one equation less for each node, and its fast
currents differ from its own solution with both carriers. Without that word
the current of the bulk in `pass` agrees with Ohmic within about 1e-3 in the fast part, and
ngspice needs more than 250 s for `bootinv`.
The ring oscillators differ because of the time steps, whose errors add up in an oscillator. In the first 4 ns of `mos/ringosc` the largest
difference is 4.4e-2 with the options of the deck and 2.7e-3 with `reltol=1e-4` and steps of at most 10 ps in both. There `onecarrier` changes ngspice by
5.5e-3 only.
That of `gmamp` at 100 GHz comes from `onecarrier`: `v(8)` is -0.69 + 1.89i here, 0.14 + 0.88i in ngspice, and
-0.67 + 1.89i in ngspice without `onecarrier`, which then needs 93 s instead of 9 s for five frequencies.
`parallel/ringosc.1u` ended in neither program: 840 s in ngspice, 915 s here.
A time step that switches a CMOS gate often runs away and is given up after 20 iterations, which is
a third of the iterations of `ringosc` in its first 5 ns.

`ppef.1d` is slow at its operating point, which takes many attempts. `.pz` makes
a dense matrix of all inner unknowns; ngspice reduces the device to a few
conductances and capacitances and misses the poles.

## Rounds

The first four are done; the last is not begun.

1. The diode in one dimension. Tests: built-in voltage, depletion width and
   capacitance of a step junction; ideal current of a long and of a short
   diode; a resistor; finer meshes converge with order 2; terminal currents
   cancel and charge is conserved; derivatives against finite differences; the
   five examples against ngspice.
2. The transistor in one dimension, graded meshes, several materials, more
   mobilities and profiles. Tests: gain from the Gummel numbers; 60 mV for a
   decade; high injection; transit time of the base; Early effect; the base that
   widens at large currents; a pnp mirrors an npn; the 16 decks and random
   structures and circuits against ngspice.
3. Two dimensions: rectangles, electrodes, insulators, contacts with a work
   function. Tests: every test of round 1 on a mesh with two rows gives the
   same numbers; a parallel-plate and an MOS capacitor; the six decks.
4. MOS transistors: surface layers, mobility by the normal field. Tests: threshold voltage and square law of a long channel; the
   decks with `numos` against ngspice.
5. Files: output of profiles, initial states, doping from process simulation,
   and a view of the inside of a device in the web simulator.

## Two dimensions

The physics of a node and of an edge is the same code as in one dimension
(`local.rs`); what is below `plane/` puts the nodes on a rectangular mesh.
The device solves per cm of its width, and only what goes to the circuit is multiplied.

**Static equations.** The matrix goes to `ohmic_linalg::Lu`, with the minimum degree
order that it finds itself. Each search starts from a copy of the factors at
equilibrium, so that no result depends on what was solved before, nor on the
number of threads.

**Avalanche.** Only the field along a current gives its carriers energy (Mayaram, eq. 3.15), and one edge of
the mesh does not tell the direction of the current. So each cell takes the means of its edges for the current and
for the field, `along = F J / |J|`, and hands `a(along) |J|` times its area to its four corners. That is the sum over
edges of one dimension where nothing changes along an axis. Taken edge by edge, the field of the gate made pairs in a
channel with 10 mV from drain to source.

**Wells.** Carriers below an insulator, or in a layer between two junctions, come and go
only by recombination, which is far less than the terms of their fluxes. Their
matrix is then singular to rounding. So the continuity equation of the node with most carriers of
such a well gives way to the sum of all equations of the well, in which the
fluxes inside cancel exactly. In one dimension this is not done yet: 25 of 64
random circuits with two MIS capacitors failed there.

**Currents of the contacts.** The current into a contact is a sum over the edges of a
line around it. Any line gives the same, but not the same rounding. The
line with the fewest carriers at equilibrium is a minimum cut, found with whole
numbers. At rest every contact has its own line, and the one with the largest
current is then set to minus the sum of the others: an inverted transistor has 11 A in
source and drain and 4e-10 A in its bulk, and the iteration never came within
`abstol` when that followed from the other two. In time the origin takes that part, which is
the source of a MOSFET, the emitter and the cathode. The displacement current of each contact is an unknown of its own.

**Search.** From the last state or from equilibrium the voltages go straight to their
values, in steps that shrink on failure and grow on success. If no step is short enough, the
device remembers that these voltages lead nowhere and does not search again. There is
no search along the current as in one dimension. A structure that snaps back
therefore ends with "no convergence" after half a minute: one of 150 random ones, at 3 V.
ngspice finds a state there. It found none within 30 s at 1.7 V to 2.1 V, in the middle of the fold.
A search along the current is the next step here.

**Surface layers.** The mobility of a cell of the layer follows D. A. Gates, eqs 4.2 and D.7:
the layer has `m(E) = mus / (1 + E ec.a + E^2 ec.b)` in its mean field, taken as
`E = a E_here + (1 - a) E_surface`, with `a` = 1/2 for electrons and 2/3 for holes, and
the cell `m(E) - a (E_surface - E_here) m'(E)`. The field at the surface is that in the insulator times the ratio
of the permittivities. A cell belongs to the layer if it begins within its
depth and touches no contact. The Debye length grows with the temperature, so
the matrix has places for all cells within twice its length at 300 K, and a layer reaches no further. The formula for the field along the channel comes last, edge by edge.

### Costs

Release build, one core, a diode with rectangular meshes (`what_a_step_costs`):

| Nodes | Entries in the factors | One iteration | Equilibrium | From zero to 0.7 V |
| --- | --- | --- | --- | --- |
| 500 | 88 798 | 2.2 ms | 8 ms | 54 ms |
| 1000 | 226 495 | 9.7 ms | 15 ms | 155 ms |
| 3000 | 1 069 424 | 43 ms | 64 ms | 710 ms |
| 6000 | 2 525 710 | 119 ms | 87 ms | 1.9 s |

With `avalanche` every node also depends on its diagonal neighbours: 1 939 973 entries for 3000 nodes, and about twice the time for an
iteration. An entry takes 16 bytes. 10 000 nodes, the most that a mesh may have, needed 360 MB in all and
57 s for a sweep of nine points. No ordering of our own is needed.

WebAssembly needs the same time: 3.0 s of processor time for a sweep of nine points with 1000 nodes,
and 2.8 s natively. The page in the browser refuses circuits of more than 10 000 unknowns, which is
about 3300 nodes. The devices made the module 175 kB larger.

### Tests against theory

- What is the same along one axis gives the numbers of one dimension within 1e-7.
- Refinement converges with order 2.
- An oxide between two contacts against a plate capacitor, and the charge of a MOS
  capacitor against the exact solution of Poisson's equation. A charge at the interface and a work
  function move its voltage as they should.
- A MOSFET with a channel of 20 to 40 um against the integral of Pao and Sah: on
  the mesh of the test up to 8 % near threshold, on one of four times as many nodes 1.4 % or
  less, and 2.3 % in saturation. The slope below threshold is right within 0.5 %.
- A depleted surface with traps has the current `q ni s A / 2` within 5 %.
- All derivatives against finite differences, with every effect at once.
- A channel in a strong field of the gate makes no pairs at a drain voltage of 10 mV.

### Against ngspice 47

150 random diodes and bipolar transistors at 550 points, and 50 random MOSFETs at 200 points:

| | Median | 90 % within | Without a result |
| --- | --- | --- | --- |
| Diodes and bipolar transistors | 1e-5 | 1.4e-3 | One point here, another in ngspice |
| MOSFETs | 2.6e-4 | 2.3e-3 | None here, three in ngspice |

What is above 1e-2 are leakage currents near `abstol`, the conductance at the base in `.ac`, and recombination at surfaces, where
[ngspice is wrong](../../docs/guide/differences-from-ngspice.md#devices-in-two-dimensions). Of the MOSFETs six with
differences of 0.4 % to 1.1 % were taken apart. They have two causes. An edge of the gate that lies exactly
on a node is a tie that the last bit of a coordinate decides, and ngspice rounds `0.600`
to another number than `0.6`. And with `surfmob` the default depth of the layer and `fieldmob` below its first cell
differ, by up to 1 % together. Without both, all six agree within 5e-6.
