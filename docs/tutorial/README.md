# Learn SPICE

This course starts from nothing and ends with you simulating your own circuits. It has 16 short lessons, and the
circuits in them run on the page, except for the two scripts of lesson 15. You need to know what voltage, current and
resistance are, and no more.

## How a lesson works

Most lessons have a goal, a circuit, something to look at, something to change, and a question at the end with its
answer folded away.

- **Run** below a netlist simulates it and shows the result there. The simulator runs in your browser, and nothing is
  sent anywhere.
- **Change** turns the netlist into a text field. Edit it, then press **Run** again, or Ctrl+Enter. **Undo changes**
  brings the original back.
- **Open in the simulator** takes the circuit to the full window, with an oscilloscope that has cursors, a trigger and
  spectra.

You cannot break anything. A circuit that makes no sense gives a message, and [lesson 13](trouble.md) explains what
such messages mean.

The lessons compare each result with a calculation by hand. Do these too: a simulator answers the question that you
asked, and only an estimate tells you whether it was the right one.

## First steps

1. [A first circuit](first-circuit.md): what a simulator does, and a voltage divider
2. [Writing a netlist](netlists.md): nodes, ground, names, units, and the trap of the letter M
3. [Sources and time](time.md): pulses and sines with `.tran`, and time steps
4. [Capacitors and coils](rc-and-rlc.md): time constants and ringing
5. [Frequency](frequency.md): `.ac`, decibels, phase and resonance

## Semiconductors

6. [Diodes](diodes.md): `.dc`, `.model`, and a curve that spans decades
7. [Rectifiers](rectifiers.md): from a sine to a direct voltage, with ripple
8. [A transistor amplifier](transistors.md): bias, operating point and gain
9. [MOSFETs](mosfets.md): an inverter, its transfer curve and its delay
10. [Op-amps and feedback](opamps.md): subcircuits, and gain traded for bandwidth

## Working with a simulator

11. [Parameters and sweeps](sweeps.md): `.param`, `.step` and `.meas`
12. [Noise and distortion](noise-and-distortion.md): `.noise` and `.four`
13. [When a simulation fails or lies](trouble.md): messages, their causes, and wrong results without a message
14. [Netlists from elsewhere](other-netlists.md): dialects and the models of vendors
15. [Scripts](scripts.md): loops and decisions with `.control`
16. [Where to go next](next-steps.md): steady states, cables, digital parts, models of your own

When you look for one fact and not for a lesson, use the [guide](../guide/README.md) or the
[reference](https://cyberdynecorp.github.io/ohmic/docs/reference/).
