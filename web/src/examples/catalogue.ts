/**
 * What the examples of the repository show. The decks themselves come from
 * `examples/`; a test checks that every deck has a line here.
 */

export type ExampleGroup =
  | "First steps"
  | "Devices"
  | "Analyses"
  | "Amplifiers"
  | "Known chips"
  | "Periodic steady states"
  | "Oscillators"
  | "Limits and yield"
  | "Schematic editors"
  | "Other dialects";

type Entry = [path: string, summary: string];

export const EXAMPLE_GROUPS: [ExampleGroup, Entry[]][] = [
  [
    "First steps",
    [
      ["divider.cir", "Two resistors and an operating point: the simplest useful netlist."],
      ["rc_step.cir", "A step charges a capacitor. Measures the time constant and the rise time."],
      ["rlc_resonance.cir", "The peak of a series resonance, and its quality factor."],
      ["rectifier.cir", "A diode and a capacitor turn a 50 Hz sine into DC. Measures the ripple."],
    ],
  ],
  [
    "Devices",
    [
      ["common_emitter.cir", "Bias point and frequency response of a transistor stage."],
      ["doped_diode.cir", "A diode from its doping alone, and the charge that leaves it when it turns off."],
      ["doped_transistor.cir", "The gain of a bipolar transistor from its doping, and how it falls at large currents."],
      ["doped_mosfet.cir", "The current of a MOSFET from its oxide and doping in two dimensions, below and above threshold."],
      ["cmos_inverter.cir", "Transfer curve, switching point and delays of two MOSFETs."],
      ["level3_inverter.cir", "An inverter with transistors of level 3, as in most vendor libraries."],
      ["bsim2_inverter.cir", "An inverter with BSIM2 transistors, for old cards of about 1 um."],
      ["quasi_saturation.cir", "A bipolar transistor for high voltages, whose curves bend early."],
      ["power_law_inverter.cir", "Three inverters with transistors of level 6, the power law of Sakurai and Newton."],
      ["bsim3_inverter.cir", "Delays of an inverter with BSIM3 transistors."],
      ["bsim4_inverter.cir", "The same with BSIM4, for a shorter channel."],
      ["hisim2_inverter.cir", "An inverter with HiSIM2 transistors, which know no threshold voltage."],
      ["hisimhv_switch.cir", "A 40 V switch with a HiSIM_HV transistor, whose drift region heats it."],
      ["soi_kink.cir", "A transistor on an insulator, whose floating body bends its curves up."],
      ["hicum_speed.cir", "A fast bipolar transistor with HICUM Level 2, which slows down at high currents."],
      ["hfet_logic.cir", "Two logic stages with heterostructure transistors, whose gates are diodes."],
      ["binned_transistor.cir", "The size of a transistor selects its card among several bins."],
      ["power_switch.cir", "A power MOSFET switches a load and heats itself."],
      ["hot_swap.cir", "A switch charges the capacitors of a board: what it loses, and whether it stands the pulse."],
      ["hot_bipolar.cir", "A bipolar transistor of the VBIC model, whose current grows as it heats itself."],
      ["varistor.cir", "A model in Verilog-A, in a file of its own: a varistor that stops a surge on the mains."],
      ["pulse_modulator.cir", "A buck converter whose pulses come from a timer and a crossing in a Verilog-A model."],
      ["crystal.cir", "A quartz crystal in Verilog-A, whose vibrations are modules inside a module."],
      ["drain_lag.cir", "A MESFET whose drain acts back on the gate only after a while."],
      ["line_reflections.cir", "Echoes on a transmission line between a driver and an open end."],
      ["crosstalk.cir", "An edge on one trace of a circuit board, and what the quiet one beside it hears."],
      ["lossy_trace.cir", "Fast bits on a long trace, which loses more the higher the frequency."],
      ["ibis/board_line.cir", "A clock from chip to chip over a trace, with the pins of an IBIS file, in three corners."],
      ["ibis/pair_line.cir", "Random bits over a differential pair, from chip to chip, and how far their eye opens."],
      ["ibis/tables_or_transistors.cir", "The same output as transistors and as an IBIS file, on the same line."],
      ["microstrip_coupler.cir", "Four strips on alumina split a wave of 5 GHz in halves, seen by its S-parameters."],
      ["layout_delay.cir", "Three inverters with the wires of their layout, whose resistors and capacitors come from a SPEF file."],
      ["rc_line.cir", "A long wire on a chip, as an exact line and as sections of resistors and capacitors."],
      ["mixed_oscillator.cir", "A digital trigger, an inverter and a flip-flop around an analog RC."],
      ["sar_converter.cir", "An analog-to-digital converter: its logic is a module in Verilog, the rest is analog."],
      ["dual_slope.cir", "A voltmeter with two slopes: its counter, states and display are a module in SystemVerilog."],
      ["converter_bench.cir", "A test bench in SystemVerilog sends bytes to a digital-to-analog converter and checks its voltage."],
      ["bit_errors.cir", "A test bench in Verilog sends random bits through a slow cable and counts those that arrive wrong."],
      ["mixed_converter.cir", "A converter whose comparator, logic and output are modules with analog and digital parts."],
      ["sigma_delta.cir", "A sigma-delta modulator as real numbers on nets (wreal), beside the same one as a circuit."],
      ["envelope_detector.cir", "Code models make, modulate and rectify a carrier, and find its envelope."],
      ["saturating_choke.cir", "An inductor whose value falls with its current, and the energy in it by idt()."],
      ["memristor_loop.cir", "A resistance that its voltage moves, and the pinched loop of its current."],
      ["saturating_transformer.cir", "Two windings on an iron core that saturates, from magnetic code models."],
    ],
  ],
  [
    "Analyses",
    [
      ["noise.cir", "Thermal noise of a resistor, by frequency and in total."],
      ["distortion.cir", "Harmonics of a transistor stage from a transient, with .four."],
      ["loop_gain.cir", "The loop gain of an amplifier with feedback and its margins, with .stb: does it ring?"],
      ["filter_poles.cir", "The poles of a third-order Butterworth filter, with .pz."],
      ["filter_ports.cir", "S-parameters of the same filter between two 50 ohm ports."],
      [
        "monte_carlo_filter.cir",
        "A filter whose parts have tolerances. The page runs the nominal values; the spread needs the command line.",
      ],
    ],
  ],
  [
    "Amplifiers",
    [
      ["amplifiers/common_emitter.cir", "Voltage gain with an inverted output, biased by a divider."],
      ["amplifiers/common_collector.cir", "The emitter follower: a gain near one and a low output resistance."],
      ["amplifiers/common_base.cir", "Input at the emitter, for a wide bandwidth."],
      ["amplifiers/cascode.cir", "Two stacked transistors avoid the Miller effect."],
      ["amplifiers/darlington.cir", "Two transistors in a row multiply their current gains."],
      ["amplifiers/differential_pair.cir", "Amplifies the difference of two inputs, with a mirror as load."],
      ["amplifiers/push_pull.cir", "A class AB output stage that drives 100 ohms."],
      ["amplifiers/jfet_common_source.cir", "A JFET stage with a very high input resistance."],
      ["amplifiers/mesfet_common_source.cir", "A GaAs transistor that amplifies up to some gigahertz."],
      ["amplifiers/bipolar_opamp.cir", "Three stages from ten transistors, closed to a gain of -10."],
      ["amplifiers/cmos_two_stage_opamp.cir", "Eight MOSFETs with Miller compensation, as a follower."],
    ],
  ],
  [
    "Known chips",
    [
      ["timer555_astable.cir", "The timer 555 in Verilog-A swings between 1/3 and 2/3 of its supply."],
      ["timer555_oneshot.cir", "The same timer makes one pulse for each trigger."],
      ["timer555_reset.cir", "Its reset wins over the trigger, and lets it go on afterwards."],
      ["timer555_priority.cir", "Its trigger wins over the threshold when both are active."],
      ["timer555_bench.cir", "A test bench in Verilog-AMS measures a 555 with a digital latch, and says PASS or fails."],
      ["opamp741_amplifier.cir", "The op-amp 741 in Verilog-A with a gain of 2: offset, slew rate and bandwidth."],
      ["opamp741_recovery.cir", "How fast the 741 comes back when its output was at the limit."],
      ["opamp741_open_loop.cir", "The gain of the 741 without feedback, from 0.1 Hz to 100 MHz."],
      ["sar_adc_10b.cir", "A SAR converter with 10 bits in Verilog-AMS. Its bench checks a ramp and a sine, code by code."],
      ["pll_cp_intn.cir", "A PLL with a charge pump makes 100 MHz from 10 MHz. Its bench checks frequency, voltage and phase after a step."],
      ["buck_sync_digital.cir", "A buck converter with a digital PID controller makes 3.3 V from 12 V. Its bench checks load steps, ripple and dead time."],
      ["buck_averaged.cir", "The loop of that converter in small signals, with its crossover and phase margin, from an average over the PWM."],
      ["buck_loop.cir", "The same loop measured in the switching converter, with a small sine at four frequencies."],
      ["buck_fast.cir", "The same converter without a clock, which runs several times faster."],
    ],
  ],
  [
    "Periodic steady states",
    [
      ["periodic/slow_bias.cir", "An amplifier without the wait for its slow bias, by .pss and .hb."],
      ["periodic/compression.cir", "How the gain shrinks as the signal grows, with .hb."],
      ["periodic/mixer.cir", "A diode mixes two tones down, with .hb."],
      ["periodic/tuned_oscillator.cir", "The frequency and swing of an LC oscillator, without its start."],
      ["periodic/sampled_noise.cir", "A switched capacitor folds the noise of its switch, by .pnoise."],
      ["periodic/blocked_mixer.cir", "The noise figure of a mixer beside a strong signal, by .pnoise."],
      ["periodic/conversion_gain.cir", "The gain of a diode mixer over the frequency, by .pac and .pxf."],
      ["periodic/supply_ripple.cir", "How much ripple of a supply stands beside the carrier of an amplifier, by .pxf."],
      ["periodic/load_pull.cir", "The best load of an amplifier for power and for efficiency, by .loadpull, with contours on a Smith chart."],
      ["periodic/load_pull_two_tones.cir", "The best load of an amplifier against the products of two tones, by .loadpull."],
      ["periodic/qpsk_amplifier.cir", "What an amplifier does to a radio signal: output power, neighbouring channels and symbols, by .env."],
      ["periodic/iq_modulator.cir", "A carrier with envelopes from tables, and how a resonator follows them, by .env."],
      ["periodic/stub_oscillator.cir", "An oscillator with a shorted line as its resonator, by .hb, with its phase noise."],
      ["periodic/phase_noise.cir", "The phase noise and jitter of an LC oscillator, by .pnoise."],
    ],
  ],
  [
    "Oscillators",
    [
      ["oscillators/astable.cir", "Two transistors switch each other on and off."],
      ["oscillators/phase_shift.cir", "Three RC sections turn the phase by 180 degrees."],
      ["oscillators/wien_bridge.cir", "A clean sine from RC parts; two diodes hold the amplitude."],
      ["oscillators/colpitts.cir", "A coil with a capacitive divider that feeds back."],
      ["oscillators/clapp.cir", "A Colpitts whose frequency a small series capacitor sets."],
      ["oscillators/hartley.cir", "A JFET with a tapped coil."],
      ["oscillators/armstrong.cir", "A second, coupled coil feeds back."],
      ["oscillators/cross_coupled_lc.cir", "Two MOSFETs drive a resonator at gigahertz, as in radio chips."],
      ["oscillators/bsim3_ring.cir", "A ring of inverters with BSIM3 transistors."],
      ["oscillators/bsim4_ring.cir", "A ring of inverters with BSIM4 transistors."],
      ["oscillators/hisim2_ring.cir", "A ring of inverters with HiSIM2 transistors."],
      ["oscillators/pierce_crystal.cir", "A CMOS inverter with a 10 MHz crystal, as in every microcontroller."],
      ["oscillators/colpitts_crystal.cir", "The crystal takes the place of the coil."],
      ["oscillators/pspice_relaxation.cir", "A netlist for PSpice: a smooth switch discharges a capacitor."],
    ],
  ],
  [
    "Limits and yield",
    [
      ["specifications/filter_tolerances.cir", "The circuit of a specification: how many filters are good if their parts vary?"],
      ["specifications/amplifier_corners.cir", "The circuit of a specification: an amplifier in the corners of a process, given by a library."],
      ["specifications/zener_regulator.cir", "The circuit of a specification: a regulator that fails with a low supply and a large load."],
      ["optimization/sallen_key.cir", "The circuit of a search for values: ohmic optimize finds parts of E24 and E6 for a low-pass filter."],
      ["optimization/amplifier.cir", "The circuit of a search for values: an amplifier that keeps its limits with the smallest current."],
      ["what_if/regulator.cir", "The circuit of two questions, for ohmic rank and ohmic faults: which part matters most, and what if one fails?"],
    ],
  ],
  [
    "Schematic editors",
    [
      ["schematics/xschem_amplifier.cir", "An amplifier drawn in Xschem, whose drawing lies beside it. Its transfer curve, the slope at the middle, and the current of every device."],
      ["schematics/kicad_preamplifier.cir", "The netlist that Ohmic makes of a schematic of KiCad, which lies beside it: two channels of a preamplifier, both from the same sheet."],
      ["schematics/kicad_regulator.cir", "The netlist of a second schematic of KiCad: 3.3 V from 12 V with a MOSFET and a shunt regulator, and a step of the load. A course goes through it."],
      ["schematics/kicad_relay_driver.cir", "A netlist in the form of KiCad: a MOSFET switches a relay, and a diode catches the current of the coil."],
    ],
  ],
  [
    "Other dialects",
    [
      ["dialects/ltspice_rectifier.cir", "A netlist for LTspice: ideal diodes and a capacitor with parasitics."],
      ["dialects/hspice_amplifier.cir", "A netlist for HSPICE: a controlled source that clips."],
      ["dialects/hspice_corners.cir", "A netlist for HSPICE: a table of corners with .data, and changes with .alter."],
      ["dialects/hspice_line_table.cir", "A netlist for HSPICE: a cable whose resistance and inductance come from a table."],
      ["dialects/pspice_loop.cir", "A netlist for PSpice: a control loop made of transfer functions."],
      ["dialects/pspice_counter.cir", "Digital devices of PSpice: a stimulus, two flip-flops and a gate that drives a filter."],
      ["dialects/pspice_igbt_clamp.cir", "An IGBT of PSpice turns an inductive load off, and a tail of current stays."],
      ["dialects/pspice_gaas_amplifier.cir", "The transistor B of PSpice, with the TriQuint model."],
      ["dialects/pspice_waveform.cir", "A sine from a table: a counter, a ROM and a converter of PSpice, and a filter."],
    ],
  ],
];

/** Decks that the page cannot run, and why. */
export const ELSEWHERE: Record<string, string> = {
  "script_load_sweep.cir": "Only the command line program runs .control scripts.",
  "script_tuning.cir": "Only the command line program runs .control scripts.",
};
