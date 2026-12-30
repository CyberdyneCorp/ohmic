# Parasitics of a layout

This crate reads the resistors and capacitors that a tool for extraction finds in a layout, and makes a network of them smaller. It knows no circuit:
`ohmic-circuit` lays the nets on the nodes of a netlist (`lay.rs`) and takes parts of the netlist to the reduction (`shrink.rs`).

## Formats

| Format | Module | Written from |
| --- | --- | --- |
| DSPF | `dspf` | "DSPF" and "Standard Parasitic Exchange Format" in Wikipedia, M. J. S. Smith, *Application-Specific Integrated Circuits*, section 17.4, and articles of Cadence on `dspf_include` |
| SPEF | `spef` | The same article on SPEF, IEEE 1481. The text of the standard is not free and was not at hand. [Files of OpenRCX](../../docs/guide/layout.md#a-file-from-openrcx) fit |

Both become a `Network`: nodes, nets with pins, resistors and capacitors. A reader takes a file as untrusted. It goes over the text once without recursion,
makes at most one part or name for a few bytes of text, stops after 20 messages, and has a limit for names, since a name map lets a short number
stand for a long name.

SPEF gives a capacitor between two nets in both of them. The network has it once, and a message says when the two values differ by more than 1 %. DSPF is
a netlist, so each of its elements counts.

## Reduction

The aim: resistors and capacitors again, fewer of them, a passive network, and a bound for the error that the user chooses.

| Method | Result | Why (not) |
| --- | --- | --- |
| **TICER** (B. N. Sheehan, *TICER: Realizable reduction of extracted RC circuits*, ICCAD 1999; *Realizable reduction of RC networks*, IEEE TCAD 26, 2007) | R and C | Chosen. It eliminates one node after the other, keeps the network sparse, and needs no solution of the whole system |
| PRIMA (A. Odabasioglu, M. Celik, L. T. Pileggi, IEEE TCAD 17, 1998) | Dense matrices for all ports | Few ports only. To make elements of the matrices gives negative ones or controlled sources |
| PACT (K. J. Kerns, A. T. Yang, IEEE TCAD 16, 1997) | R and C with dense blocks | The same with many ports, and eigenvalues of large matrices |

### One node

Let a node have conductances g<sub>i</sub> and capacitances c<sub>i</sub> to its neighbours, ground among them, with the sums G and C. Its elimination puts between
each two neighbours

- the conductance g<sub>i</sub> g<sub>j</sub> / G, and
- the capacitance (g<sub>i</sub> c<sub>j</sub> + g<sub>j</sub> c<sub>i</sub>) / G.

These are the first two terms of the exact admittance (g<sub>i</sub> + s c<sub>i</sub>)(g<sub>j</sub> + s c<sub>j</sub>) / (G + s C) in s, but for a term −g<sub>i</sub> g<sub>j</sub> C / G², which would
be a negative capacitance. All values are positive, so the network stays passive. At DC it is exact. The term that is left out lies between two nodes
that have the same voltage in the first moment, so total capacitances and Elmore delays are exact, too. The tests check all of this.

### The bound

This bound is our own; the papers choose nodes by their time constant without one. Let θ = ω C / G ≤ 1 at the highest frequency. For the error E of the
star of one node, and any voltages v at its neighbours, the terms give

|E(v)| ≤ Σ |e<sub>ij</sub>| |v<sub>i</sub> − v<sub>j</sub>|² ≤ 2 θ (Re Y'(v) + Im Y'(v)) ≤ 2√2 θ |Y'(v)|,

where Y'(v) = v* Y' v belongs to the new star: e<sub>ij</sub> is at most θ (g<sub>i</sub> g<sub>j</sub> + ω (g<sub>i</sub> c<sub>j</sub> + g<sub>j</sub> c<sub>i</sub>)) / G + ω² c<sub>i</sub> c<sub>j</sub> / G, and the last term summed over the pairs is at
most θ times the energy of the capacitors. The stars of nodes of which no two are neighbours have no part in common, so the same holds for all of them together
with ε = 2√2 max θ, and for the rest of the network around them, which only adds to Y'.

Let S and S' be the admittances at the nodes that stay, before and after such a round, and w and w' the voltages inside that belong to v. Then
S'(v) − S(v) is E between w and w'. With the inequality of Cauchy and Schwarz over the branches it is at most ε √(|Y'(w)| |S'(v)|), and |Y'(w)| ≤ |S(v)| / (1 − ε).
With κ = ε / √(1 − ε) and r = S'(v) / S(v) that is |r − 1| ≤ κ √|r|, from which 1 + |r − 1| ≤ e<sup>2 asinh(κ/2)</sup> ≤ e<sup>κ</sup>. The factors of the rounds multiply:

|S<sub>reduced</sub>(v) − S<sub>full</sub>(v)| ≤ (e<sup>Σκ</sup> − 1) |S<sub>full</sub>(v)|

for all voltages at the nodes that stay and all frequencies up to the highest one. More admittances with positive real and imaginary parts around the network, such as
those of other wires and gates, only make the relative error smaller.

Negative capacitors, which some tools write, break the proof. Their nodes stay, as do nodes that have only capacitors.

### The order

An error δ allows Σκ ≤ ln(1 + δ). `reduce` starts with nodes 4096 times quicker than that allows, takes rounds of nodes that are no neighbours until none is
left, and doubles the limit. A round costs the κ of its slowest node. Nodes without a capacitor cost nothing. A node goes only if that makes no more
elements than it had, and if it has at most 24 neighbours, so the time is nearly proportional to the size.

The bound is a worst case. Measured errors are in [the notes on performance](../../docs/performance.md#parasitics-of-a-layout).

A patent covers a different method of removing small elements, by the spanning tree of the circuit (US 7 243 313, listed as expired). This is no legal advice, and no
search for others was made.
