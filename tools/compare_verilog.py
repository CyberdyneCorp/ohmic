#!/usr/bin/env python3
"""Compare published models in Verilog-A in Ohmic and ngspice.

Name a folder with the sources, and one with the same models compiled for ngspice,
as `ekv26.osdi` for `ekv26.va`. Neither is part of this project. Models that are
missing are left out. ngspice is a development tool only: name it with NGSPICE or
have it on PATH.

    points     one device at bias points in all regions, for some cards, sizes and
               polarities at -40, 27 and 125 degrees
    inverter   transfer curve of an inverter, and its response to a pulse
    ring       period and swing of a ring oscillator
    amplifier  transfer curve, gain over frequency and response to a pulse of one transistor
               with a resistor

At the bias points nothing but the model differs, because each terminal has a source.
The error of a current or of a noise density is relative to its own value, but at
least 0.1 pA and 1e-30 A^2/Hz. Currents that differ by less than `abstol` count as
equal: 1e-15 A, or 1e-12 A where ngspice finds no or a false operating point with that.
That of a conductance (g) or a capacitance (c) is relative to the largest one of the
device, but at least 0.1 nS and 1e-18 F. `g own` and `c own` are relative to their own
values, at least 0.1 pS and 1e-20 F, and only shown.

Some models are compared `by ramps`: all voltages rise from zero together, and the
conductances of ngspice are differences of its currents. MVSG needs that, because ngspice
often takes a false operating point of it for true, with nodes at 170 V. PSP104 with `cf`
needs it, because the conductances that ngspice shows are not the slopes of its currents.
Capacitances and noise are left out there.

Some cases are left out, because ngspice contradicts itself or fails in them:
- The noise of VBIC and PSP103 with `m=3` is not that of three devices in parallel.
- The capacitances of a reversed BSIM4 with `rgatemod=3` are not those that its currents
  have in `.tran`.
- The noise of BSIM-BULK with `tnoimod=1` lacks the part that comes over the charge at the
  gate. The drain has it if the device is reversed or has resistors at drain and gate. A
  model of ten lines whose noise follows by hand shows it too.
- ngspice finds no operating point of BSIM-SOI 101 with a body contact and `bodymod`.
  Results that Berkeley publishes with the model cover that.
- ngspice ends with a segmentation fault in the ring of L-UTSOI with charges.
"""

import argparse
import itertools
import math
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

from compare_bsim import Refused, worst_error
from compare_ngspice import canonical, interpolate, oscillation, read_plots
from compare_pdk import LEAST, matrix_error, merge, report, shared_error

TEMPERATURES = (-40, 27, 125)
STAGES = 11
# Shares of the supply at drain, gate, source and bulk: saturation, triode, weak
# inversion with back bias, off, accumulation, reversed, and a forward bulk diode.
MOS_POINTS = (
    (1, 1, 0, 0),
    (0.03, 1, 0, 0),
    (0.6, 0.35, 0, -0.25),
    (1, 0, 0, 0),
    (0.5, -0.8, 0, 0),
    (0, 0.7, 0.5, 0),
    (0.4, 0.9, 0, 0.3),
)
# Volts at collector, base and emitter: forward, saturation, off, reversed, high current.
BIPOLAR_POINTS = ((1.5, 0.75, 0), (0.1, 0.8, 0), (2, 0, 0), (0, 0.75, 1), (1, 0.95, 0))


@dataclass(frozen=True)
class Published:
    name: str
    file: str  # without the extension
    module: str
    pins: str
    points: tuple
    cards: tuple = ("",)
    sizes: tuple = ("",)
    polarities: tuple = (("", 1),)
    supply: float = 1.0
    define: str = ""  # macros for Ohmic, which the compiled file has already
    abstols: tuple = (1e-15, 1e-12)  # the first with which ngspice finds an operating point counts
    least_conductance: float = 1e-10  # what rounding is measured against, in siemens
    noisy: str = ""  # the pin whose noise is measured, or nothing for a model without
    ramps: bool = False  # compared by ramps, as said above
    ring: float = 40  # nanoseconds
    pair: tuple = ()  # sizes of the n and p transistors of an inverter, for a model that has one
    stage: "Stage | None" = None  # the amplifier with one transistor, for a model that has one


@dataclass(frozen=True)
class Stage:
    """An amplifier with a grounded source or emitter and a resistor to the supply."""

    supply: float
    load: str
    bias: float
    swing: float  # of the input pulse
    size: str
    step: float = 0.5  # the longest in the response to a pulse, in picoseconds


# With a smaller tolerance ngspice takes false operating points of these models for true:
# a gate resistor of BSIM4 has 0.7 mA then, although 23 pA leak through the gate.
LOOSE = (1e-12,)


PAIR = ("l=0.5u w=1u", "l=0.5u w=2u")


def mos(name, file, module, supply, sizes, cards=("",), abstols=Published.abstols, **more):
    types = (("type=1", 1), ("type=-1", -1))
    more = {"pins": "dgsb", "noisy": "d", "pair": PAIR} | more
    points = more.pop("points", MOS_POINTS)
    return Published(
        name, file, module, points=points, cards=cards, sizes=sizes, polarities=types, supply=supply, abstols=abstols, **more
    )


POLARITIES = (("type=1", 1), ("type=-1", -1))


def bipolar(name, file, module, cards, pins="cbes", **more):
    points = tuple((*point, 0)[: len(pins)] for point in BIPOLAR_POINTS)
    more = {"stage": Stage(2, "1k", 0.8, 0.08, "")} | more
    return Published(name, file, module, pins, points, cards, polarities=POLARITIES, abstols=LOOSE, noisy="c", **more)


PSP_SIZES = ("l=0.13u w=0.5u", "l=1u w=10u", "l=10u w=0.3u")
JUNCTIONS = "swjuncap=3 absource=1p lssource=2u lgsource=1u abdrain=1p lsdrain=2u lgdrain=1u"
MODELS = (
    mos("EKV 2.6", "ekv26", "ekv_va", 2, ("l=0.5u w=2u", "l=1u w=10u", "l=10u w=1u")),
    mos(
        "BSIM4",
        "bsim4",
        "bsim4va",
        1.2,
        ("l=60n w=0.3u", "l=0.1u w=1u nf=4", "l=1u w=10u"),
        (
            "",
            "rdsmod=1 rgatemod=1 rsh=10 ngcon=1 xgw=0.1u nrd=1 nrs=1",
            "rgatemod=2 igcmod=1 igbmod=1 capmod=2 toxe=1.8n",
            "mobmod=2 fnoimod=0 tnoimod=1 diomod=0 capmod=1",
            "mobmod=1 capmod=0 diomod=2 permod=0 geomod=1",
        ),
        LOOSE,
    ),
    mos("PSP103", "psp103", "psp103va", 1.2, PSP_SIZES, ("", "swigate=1 swgidl=1 swimpact=1", JUNCTIONS)),
    mos("PSP103 binned", "psp103", "psp103va", 1.2, PSP_SIZES, ("swgeo=2",)),
    mos("PSP103 with charges", "psp103_nqs", "pspnqs103va", 1.2, PSP_SIZES[:2], ("swnqs=5", "swnqs=1", "swnqs=0")),
    mos("PSP103 self-heating", "psp103t", "psp103tva", 1.2, PSP_SIZES[:2], ("rtho=1e6 ctho=1e-13",)),
    Published(
        "JUNCAP200",
        "juncap200",
        "juncap200",
        "ak",
        tuple((volts, 0) for volts in (-8, -1, 0.3, 0.7, 0.9)),
        ("", "swjunexp=1", "ab=1e-10 ls=4e-5 lg=1e-5 idsatrbot=1e-10 ctatbot=1e3 cbbtbot=1e-12"),
        polarities=(("type=1", 1), ("type=-1", -1)),
        noisy="a",
    ),
    Published(
        "R3",
        "r3_cmc",
        "r3_cmc",
        "1c2t",
        ((1, 0, 0, 0), (3, 0, 1, 0), (-2, -3, 0, 0), (0.01, 1, 0, 20)),
        ("", "sw_et=0 rsh=1000 dfinf=0.01 dfw=0.1", "rsh=300 tc1=1e-3 tc2=1e-6 gth0=1e-5 cth0=1e-12 kfn=1e-20 rc=50"),
        ("l=1u w=1u", "l=20u w=2u"),
        (("type=-1", 1), ("type=1", -1)),
        noisy="1",
    ),
    Published(
        "VBIC 1.3",
        "vbic_1p3",
        "vbic13_4t",
        "cbes",
        tuple((*point, 0) for point in BIPOLAR_POINTS),
        (
            "",
            "rcx=20 rci=60 re=2 rbx=10 rbi=100 cje=10f cjc=8f tf=10p tr=1n vef=20 kfn=1e-12",
            "rcx=20 rci=60 vo=2 gamm=1e-11 hrcf=1 rs=30 cjcp=10f isp=1e-18 ikf=5m qtf=0.1 itf=10m xtf=5 vtf=2",
        ),
        polarities=(("type=1", 1), ("type=-1", -1)),
        define="define=__NGSPICE__",
        abstols=LOOSE,
        least_conductance=1e-9,  # some of its series resistors are a milliohm
        noisy="c",
    ),
    Published(
        "MOSVAR",
        "mosvar",
        "mosvar",
        "gib",
        tuple((volts, 0, 0) for volts in (-2, -0.6, 0, 0.6, 2)),
        ("", "swigate=1"),
        ("l=1u w=1u", "l=0.3u w=5u"),
        (("type=-1", 1), ("type=1", -1)),
        noisy="g",
    ),
    Published("cap_cmomi", "cap_cmomi", "cap_cmomi", "pms", ((1, 0, 0),), sizes=("", "l=21u w=9u", "l=5u w=30u m=2")),
    Published("cap_cmomf", "cap_cmomf", "cap_cmomf", "pm", ((1, 0),), sizes=("", "l=21u w=9u", "l=5u w=30u m=2")),
)


# The standards of the Compact Model Coalition. The cards are our own: round numbers of the
# usual size, first a typical transistor and then the options of the model one after another.
LOGIC = Stage(1.0, "5k", 0.5, 0.4, "l=0.1u w=1u")
BULK = "toxe=2n ndep=3e24 vfb=-0.9 cit=1m eta0=0.05 pclm=0.1 pdiblc=1m ua=0.5 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cf=10p"
CMG = "eot=1n phig=4.45 cit=1m dvt0=0.2 eta0=0.1 ua=0.5 pclm=0.05 rdsw=100 cfs=50p cfd=50p"
CMG_LEAKS = "igcmod=1 igbmod=1 gidlmod=1 agidl=10p iimod=1 alpha0=1n beta0=10"
IMG = "eot1=1n eot2=10n phig1=4.5 cgsl=50p cfs=50p rdsw=100 lovs=2n"
SOI = "tox=2n nch=1e18 k1=0.4 tsi=50n tbox=0.1u cgso=0.1n cgdo=0.1n ntun=5 isdif=1u isrec=1m"
SOI_BSIM_BULK = "toxe=2n ndep=2e24 vfb=-0.9 cit=1m eta0=0.05 tsi=50n tbox=0.1u cgso=0.1n cgdo=0.1n cgsl=50p isdif=1u isrec=1m"
PSP = "toxo=2n nsubo=5e23 uo=0.04 vfbo=-0.9 rsw1=30 lov=20n lovd=20n"
UTSOI = "toxe=1.2n tsi=7n tbox=25n vfb=0.1 thesat=1 mue=0.5 cov=0.2f covd=0.2f cfr=0.1f cfrd=0.1f psce=0.05 cf=0.05"
UTSOI_PAIR = ("l=50n w=0.5u areaq=25f", "l=50n w=1u areaq=50f")
HICUM = (
    "c10=1e-30 qp0=20f ibeis=1e-19 ibcis=1e-18 rbi0=50 rbx=20 re=5 rcx=10 cjei0=10f cjep0=5f cjci0=5f cjcx0=5f"
    " t0=1p tef0=0.2p thcs=5p rci0=50 kf=1e-10"
)
HEMT = "voff=-2 ua=1n eta0=0.05 lambda=0.01 cgso=0.1p cgdo=20f cdso=50f cfg=10f lsg=0.5u ldg=2u tnmod=1 fnmod=1"
MVSG = "cth=1n"
# ngspice comes near to the waveform of this transistor only with very short steps, and
# Ohmic has it with any: 0.5 ps and 0.02 ps give the same within 4e-6.
SMOOTH = Stage(2, "1k", 0.8, 0.08, "", 0.02)
FINGER = ("l=0.25u w=200u",)
# Shares of the supply for a transistor that conducts at 0 V: on, triode, weak inversion, off,
# reversed, and a gate that conducts.
HEMT_POINTS = ((1, 0, 0, 0), (0.05, 0, 0, 0), (0.7, -0.18, 0, 0), (1, -0.5, 0, 0), (0, -0.1, 0.3, 0), (0.2, 0.15, 0, 0))
HOT = {"pair": (), "stage": LOGIC}
FOUR = {"pins": "dgse"}
FORWARD = tuple(point for point in MOS_POINTS if point[0] > point[2])
# The channels are short, so that the ring has many periods in its time.
SHORT = ("l=0.1u w=1u", "l=0.1u w=2u")
# ngspice leaves up to 1e-13 A in the sum of the currents of a device with resistors at its
# terminals, and Ohmic does not. So that much is no difference of the models.
SERIES = {"abstols": LOOSE, "least_conductance": 1e-9}
CONTACTED = tuple((*point[:3], 0, point[3]) for point in MOS_POINTS)
MODELS += (
    mos(
        "BSIM-BULK 107",
        "bsimbulk",
        "bsimbulk",
        1.2,
        ("l=60n w=0.3u", "l=0.1u w=1u nf=4", "l=1u w=10u"),
        (
            BULK,
            "",
            f"{BULK} igcmod=1 igbmod=1 gidlmod=1 agidl=1n alpha0=1n beta0=10",
            f"{BULK} as=0.1p ad=0.2p ps=1u pd=2u jsws=1p cjswgs=0.3n jtss=1u ijthsfwd=1m rsh=10",
            f"{BULK} geomod=1 rgeomod=1 rsh=10 dmcg=50n rdsmod=1 rgatemod=1 rshg=10 xgw=0.1u",
            f"{BULK} rdsmod=2 rgatemod=2 cvmod=1 covmod=1 fnoimod=1",
            f"{BULK} rgatemod=3 rbodymod=1 rshg=10 asymmod=1 u0r=0.05",
            f"{BULK} edgefet=1 sslmod=1 dgammaedge=0.1 mobscale=1",
            f"{BULK} hvmod=1 hvcap=1 hvcaps=1 rdlcw=200 iimod=1",
        ),
        stage=LOGIC,
    ),
    mos(
        "BSIM-BULK 107 correlated noise",
        "bsimbulk",
        "bsimbulk",
        1.2,
        ("l=60n w=0.3u", "l=1u w=10u"),
        (f"{BULK} tnoimod=1",),
        points=FORWARD,
        pair=(),
    ),
    mos("BSIM-BULK 107 self-heating", "bsimbulk", "bsimbulk", 1.2, ("l=60n w=0.3u",), (f"{BULK} shmod=1 rth0=0.1 cth0=1u",), **HOT),
    mos(
        "BSIM-CMG 112",
        "bsimcmg",
        "bsimcmg_va",
        0.8,
        ("l=20n nfin=2", "l=100n nfin=10 nf=2"),
        (
            CMG,
            "",
            f"{CMG} {CMG_LEAKS}",
            f"{CMG} bulkmod=1 {CMG_LEAKS}",
            f"{CMG} geomod=1 rdsmod=1 rgatemod=1 cgeomod=1 covs=0.1n",
            f"{CMG} geomod=2 rdsmod=2 rgatemod=2 nqsmod=1 rshs=10 nrs=1 nrd=1",
            f"{CMG} geomod=3 dia=10n nqsmod=2 fnmod=1",
            f"{CMG} geomod=5 iimod=2 tnoimod=1 fnmod=2",
            f"{CMG} rgeomod=1 cgeomod=2 asymmod=1 cvmod=1 tempmod=1 cryomod=1",
        ),
        **FOUR,
        **SERIES,
        ring=4,
        pair=("l=50n nfin=5", "l=50n nfin=10"),
        stage=Stage(0.8, "10k", 0.4, 0.35, "l=50n nfin=4"),
    ),
    mos(
        "BSIM-CMG 112 self-heating",
        "bsimcmg",
        "bsimcmg_va",
        0.8,
        ("l=20n nfin=2",),
        (f"{CMG} shmod=1 rth0=0.1 cth0=1u",),
        **FOUR,
        pair=(),
        stage=Stage(0.8, "10k", 0.4, 0.35, "l=50n nfin=4"),
    ),
    mos(
        "BSIM-IMG 103",
        "bsimimg",
        "bsimimg",
        0.9,
        ("l=30n w=0.5u", "l=0.2u w=1u nf=2"),
        (
            IMG,
            "",
            f"{IMG} igcmod=1 igbmod=1 gidlmod=1 alpha0=1n beta0=10",
            f"{IMG} rdsmod=1 rgatemod=1 rshg=10 nqsmod=1 fnmod=1",
            f"{IMG} rdsmod=2 tnoimod=1 rshs=10 nrs=1 nrd=1 nfmod=1",
        ),
        stage=LOGIC,
    ),
    mos("BSIM-IMG 103 self-heating", "bsimimg", "bsimimg", 0.9, ("l=30n w=0.5u",), (f"{IMG} shmod=1 rth0=0.1 cth0=1u",), **HOT),
    mos(
        "BSIM-SOI 4.7",
        "bsimsoi",
        "bsimsoi",
        1.5,
        ("l=0.1u w=1u", "l=1u w=5u nf=2"),
        (
            SOI,
            "",
            f"{SOI} igcmod=1 igbmod=1 gidlmod=1 agidl=1n iiimod=1 alpha0=1n",
            f"{SOI} soimod=1 rdsmod=1 rgatemod=1 rshg=10",
            f"{SOI} soimod=2 capmod=3 mobmod=2 tnoimod=1",
            f"{SOI} soimod=3 mobmod=3 fnoimod=0 tnoimod=2 rgatemod=2",
            f"{SOI} rgatemod=3 mobmod=4 tnoimod=3",
        ),
        **FOUR,
        **SERIES,
        stage=LOGIC,
    ),
    mos(
        "BSIM-SOI 4.7 with body contact",
        "bsimsoi",
        "bsimsoi",
        1.5,
        ("l=0.1u w=1u", "l=1u w=5u nf=2"),
        (SOI, f"{SOI} rbodymod=1 rgatemod=3 mobmod=4", f"{SOI} soimod=1 rbodymod=1 igcmod=1"),
        pins="dgsep",
        points=CONTACTED,
        pair=(),
        **SERIES,
    ),
    mos("BSIM-SOI 4.7 self-heating", "bsimsoi", "bsimsoi", 1.5, ("l=0.1u w=1u",), (f"{SOI} shmod=1 rth0=0.05 cth0=1u",), **FOUR, **HOT),
    mos(
        "BSIM-SOI 101",
        "bsimsoi101",
        "bsimsoi",
        1.2,
        ("l=0.1u w=1u", "l=1u w=5u nf=2"),
        (
            SOI_BSIM_BULK,
            "",
            f"{SOI_BSIM_BULK} igcmod=1 igbmod=1 gidlmod=1 agidl=1n iiimod=1 alpha0=1n",
            f"{SOI_BSIM_BULK} soimod=1 rdsmod=1 rgatemod=1 rshg=10 tnoimod=1",
            f"{SOI_BSIM_BULK} rdsmod=2 rgatemod=2 cvmod=1 covmod=1 fnoimod=1",
            f"{SOI_BSIM_BULK} rgatemod=3 bodymod=1 asymmod=1 edgefet=1 sslmod=1",
            f"{SOI_BSIM_BULK} soimod=1 pdemod=1 iiimod=2 gmcmod=1",
        ),
        **FOUR,
        **SERIES,
        ring=4,
        pair=SHORT,
        stage=LOGIC,
    ),
    mos(
        "BSIM-SOI 101 with body contact",
        "bsimsoi101",
        "bsimsoi",
        1.2,
        ("l=0.1u w=1u", "l=1u w=5u nf=2"),
        (SOI_BSIM_BULK, f"{SOI_BSIM_BULK} soimod=1 igcmod=1 igbmod=1"),
        pins="dgseb",
        points=CONTACTED,
        pair=(),
        **SERIES,
    ),
    mos(
        "BSIM-SOI 101 self-heating",
        "bsimsoi101",
        "bsimsoi",
        1.2,
        ("l=0.1u w=1u",),
        (f"{SOI_BSIM_BULK} shmod=1 rth0=0.05 cth0=1u",),
        **FOUR,
        **HOT,
    ),
    mos(
        "PSP104",
        "psp104",
        "psp104va",
        1.2,
        PSP_SIZES,
        (
            PSP,
            "",
            f"{PSP} swigate=1 iginvlw=10 igovw=5 swgidl=1 agidlw=1 swimpact=1 a1o=1",
            f"{PSP} {JUNCTIONS} swjunasym=1",
            f"{PSP} swnud=2 gfacnudo=0.5 swedge=1 fbetedge=1 swdelvtac=1 delvtaco=0.05",
            f"{PSP} swqsat=1 swqpart=1 rgo=50 rsh=10 nrs=1 nrd=1 rbulko=100 rwello=100 rjunso=100 rjundo=100",
            "swgeo=0 cs=0.5 xcor=0.1 rg=50",
        ),
        pair=SHORT,
        stage=LOGIC,
    ),
    mos("PSP104 with cf", "psp104", "psp104va", 1.2, PSP_SIZES, (f"{PSP} cfl=1m", "swgeo=0 cs=0.5 xcor=0.1 cf=0.1"), pair=SHORT, ramps=True),
    mos(
        "PSP104 with charges",
        "psp104_nqs",
        "pspnqs104va",
        1.2,
        PSP_SIZES[:2],
        tuple(f"{PSP} swnqs={n}" for n in (5, 1, 0, 2, 3, 9)),
        pair=SHORT,
    ),
    mos("PSP104 self-heating", "psp104t", "psp104tva", 1.2, PSP_SIZES[:2], (f"{PSP} rtho=1e6 ctho=1e-13",), **HOT),
    mos(
        "L-UTSOI 102",
        "L_UTSOI_102",
        "l_utsoi",
        1.0,
        ("l=50n w=0.5u areaq=25f", "l=1u w=5u areaq=5p"),
        (
            UTSOI,
            "",
            f"{UTSOI} swigate=1 iginv=1u igovinv=1u igovacc=1u swgidl=1 agidl=1u swimpact=1 a1=1",
            f"{UTSOI} swsubdep=1 swpdep=1 rsig=0.1 xcor=0.1 fntexc=0.1",
            f"{UTSOI} swcryo=1 swign=0 swstress=0 nfe=0.1",
            "swscale=1 toxeo=1.2n tsio=7n tboxo=25n vfbo=0.1 lovo=5n lovdo=5n swstress=2",
        ),
        pair=UTSOI_PAIR,
        stage=LOGIC,
    ),
    mos("L-UTSOI 102 with charges", "L_UTSOI_102_nqs", "l_utsoi", 1.0, ("l=1u w=5u areaq=5p",), (UTSOI, f"{UTSOI} swsubdep=1 rsig=0.1"), pair=()),
    mos("L-UTSOI 102 self-heating", "L_UTSOI_102", "l_utsoi", 1.0, ("l=50n w=0.5u areaq=25f",), (f"{UTSOI} swshe=1 rth=1e5 cth=1e-12",), **HOT),
    bipolar(
        "HICUM L2 2.34",
        "hicumL2V2p34",
        "hic2_full",
        (
            HICUM,
            "",
            f"{HICUM} favl=2 qavl=20f cjs0=20f iscs=1e-18 itss=1e-18 rsu=100 csu=5f ireis=1e-15 ibets=1e-10 fcrbi=0.2",
            f"{HICUM} flnqs=1 alqf=0.2 alit=0.4 ich=5m latb=1 latl=1 vcbar=0.05 icbar=1m",
            f"{HICUM} flcono=1 cfbe=-2 kfre=1e-12 cbepar=2f cbcpar=2f fbcpar=0.5 fbepar=0.5",
        ),
        least_conductance=1e-9,
    ),
    bipolar("HICUM L2 2.34 self-heating", "hicumL2V2p34", "hic2_full", (f"{HICUM} flsh=1 rth=1k cth=1n", f"{HICUM} flsh=2 rth=1k cth=1n zetarth=0.5")),
    bipolar(
        "MEXTRAM 505",
        "bjt505",
        "bjt505_va",
        (
            "",
            "exmod=2 exphi=0 exavl=1 exsub=0 swavl=2 kavl=1",
            "exmod=3 xrec=0.2 deg=0.05 kc=1 ftaun=0.5 swavl=3 isibrel=1f",
            "exmod=0 swavl=0 swvchc=1 swvjunc=1 swqex=1 kc=2 ke=0.2 swvsch=1 izeb=1p izcb=1p swjbrcb=1",
            "rcblx=10 rcbli=10 icss=1e-17 xisubi=0.3 swvjunc=2 cbeo=5f cbco=5f ibis=1e-19 ibfs=1f",
        ),
    ),
    bipolar("MEXTRAM 505 self-heating", "bjt505t", "bjt505t_va", ("rth=1k cth=1n", "rth=1k cth=1n ath=0.5")),
    bipolar("MEXTRAM 505 without substrate", "bjtd505", "bjtd505_va", ("", "kc=1 ftaun=0.5"), pins="cbe", stage=SMOOTH),
    bipolar("MEXTRAM 505 without substrate, self-heating", "bjtd505t", "bjtd505t_va", ("rth=1k cth=1n",), pins="cbe", stage=SMOOTH),
    Published(
        "ASM-HEMT 101",
        "asmhemt",
        "asmhemt",
        "dgsb",
        HEMT_POINTS,
        (
            f"{HEMT} shmod=0",
            "",
            f"{HEMT} shmod=0 gatemod=1 rgatemod=1 rshg=1 rdsmod=1",
            f"{HEMT} trapmod=1",
            f"{HEMT} trapmod=2",
            f"{HEMT} trapmod=3",
            f"{HEMT} fp1mod=1 fp2mod=2 cfp1scale=0.1 csubscalei=0.1 adosi=1 cj0=10f",
            f"{HEMT} fp1mod=1 fp2mod=1 fp3mod=2 fp4mod=2",
        ),
        FINGER,
        supply=10,
        noisy="d",
        stage=Stage(20, "100", -1.5, 0.8, FINGER[0]),
    ),
    Published(
        "MVSG-RF 1.0",
        "mvsg_rf",
        "mvsg_rf_1_0_0",
        "dgs",
        tuple(point[:3] for point in ((1, 0, 0), (0.05, 0, 0), (0.5, -0.4, 0), (1, -0.6, 0), (0, -0.2, 0.3), (0.2, 0.1, 0))),
        (MVSG, "", "rth=0", "mtheta=0.1 lamda=0.01 rsh=400 cifm=0.2n zeta=1m"),
        ("l=0.105u w=25u", "l=0.25u w=100u"),
        POLARITIES,
        supply=10,
        ramps=True,
        **SERIES,
        stage=Stage(15, "500", -2, 1, "w=25u"),
    ),
)


@dataclass(frozen=True)
class Case:
    """A device at a temperature, with everything but its voltages."""

    model: Published
    card: str
    size: str
    polarity: tuple
    celsius: float

    @property
    def points(self):
        scale = self.model.supply * self.polarity[1]
        return [dict(zip(self.model.pins, (scale * share for share in point))) for point in self.model.points]

    def __str__(self):
        parts = (self.model.name, self.card, self.size, self.polarity[0], f"{self.celsius} C")
        return ", ".join(part for part in parts if part)


class Bench:
    """Both programs, the models, and a folder for files."""

    def __init__(self, args, programs, folder):
        self.programs, self.folder = programs, folder
        self.sources = {path.stem: path.resolve() for path in args.sources.rglob("*.va")}
        self.compiled = {path.stem: path.resolve() for path in args.compiled.rglob("*.osdi")}

    def has(self, model):
        return model.file in self.sources and model.file in self.compiled

    def run(self, program, model, lines, celsius=27):
        """Return the plots of a deck as [{signal: values}]."""
        folder = Path(tempfile.mkdtemp(dir=self.folder))
        source, out = folder / "deck.cir", folder / "out.raw"
        load = [f'.hdl "{self.sources[model.file]}" {model.define}'] if program == "ohmic" else []
        source.write_text("\n".join(["Published model", *load, *lines, f".temp {celsius}", ".end", ""]))
        # Without `optran` ngspice takes a short transient for an operating point when
        # its iterations fail, and charges that still move spoil the currents.
        settings = [f"osdi '{self.compiled[model.file]}'", "optran 1 1 1 0 0 0", ""]
        (folder / ".spiceinit").write_text("\n".join(settings))
        path = self.programs[program]
        command = [path, "run", "-q", "-o", out, source] if program == "ohmic" else [path, "-b", "-r", out, source]
        try:
            done = subprocess.run(command, capture_output=True, text=True, timeout=300, cwd=folder)
        except subprocess.TimeoutExpired:
            raise Refused(f"{program}: no end after 300 s") from None
        plots = list(read_plots(out)) if out.exists() else []
        if not plots:
            text = [line.strip() for line in (done.stderr + done.stdout).splitlines() if "rror" in line]
            raise Refused(f"{program}: {' '.join(text[:3])[:300] or 'no results'}")
        shutil.rmtree(folder)
        return [dict(zip(map(canonical, names), columns)) for _, names, columns in plots]


def tight(least):
    return f".options reltol=1e-6 abstol={least} vntol=1e-9 gmin=1e-20"


def devices(case, copies):
    """A device for each of `copies`: its voltages, and the pin with a signal."""
    pins = case.model.pins
    # ngspice takes a parameter at an element only if the file declares it so. In some
    # files the size is not, but it can always stand in the model.
    size = " ".join(word for word in case.size.split() if not word.startswith("m="))
    multiplier = " ".join(word for word in case.size.split() if word.startswith("m="))
    lines = [f".model dut {case.model.module} {case.polarity[0]} {size} {case.card}"]
    for at, (point, excited) in enumerate(copies):
        lines.append(f"n{at} {' '.join(f'{pin}{at}' for pin in pins)} dut {multiplier}")
        lines += [f"v{pin}{at} {pin}{at} 0 dc {point[pin]:.12g} ac {int(pin == excited)}" for pin in pins]
    return lines


def solve(bench, program, case, options, analysis, copies):
    """The complex currents into the terminals of each copy, as [{pin: current}].

    Each copy has a circuit of its own in ngspice, which does not always find the operating
    point of many compiled models together.
    """
    together = len(copies) if program == "ohmic" else 1
    found = []
    for first in range(0, len(copies), together):
        some = copies[first : first + together]
        plots = bench.run(program, case.model, [options, analysis, *devices(case, some)], case.celsius)
        signals = plots[-1] if analysis == ".op" else next(plot for plot in plots if "frequency" in plot)
        found += [{pin: -signals[f"i(v{pin}{at})"][0] for pin in case.model.pins} for at in range(len(some))]
    return found


def ramped(bench, program, case, options, points):
    """The currents into the terminals for each set of voltages, reached from zero."""
    found = []
    for point in points:
        lines = devices(case, [(point, None)])[:2] + ["vramp ramp 0 0", ".dc vramp 0 1 0.02"]
        lines += [f"e{pin} {pin}0 0 ramp 0 {volts:.12g}" for pin, volts in point.items()]
        plot = bench.run(program, case.model, [options, *lines], case.celsius)[-1]
        found.append({pin: -plot[f"i(e{pin})"][-1] for pin in point})
    return found


def slopes(bench, case, options):
    """The conductances in ngspice as differences of its currents over 2 mV."""
    step, rows = 1e-3, []
    for point in case.points:
        row = {}
        for moved in point:
            ends = [point | {moved: point[moved] + shift} for shift in (step, -step)]
            up, down = ramped(bench, "ngspice", case, options, ends)
            row |= {f"g({pin},{moved})": (up[pin] - down[pin]) / (2 * step) for pin in point}
        rows.append(row)
    return rows


def currents(bench, program, case, options):
    if case.model.ramps:
        found = ramped(bench, program, case, options, case.points)
        return [{f"i({pin})": value for pin, value in row.items()} for row in found]
    found = solve(bench, program, case, options, ".op", [(point, None) for point in case.points])
    return [{f"i({pin})": value for pin, value in row.items()} for row in found]


def admittances(bench, program, case, options):
    """Conductances and capacitances, as currents into the terminals per volt."""
    if case.model.ramps and program == "ngspice":
        return slopes(bench, case, options)
    frequency, pins = 1 / (2 * math.pi), case.model.pins
    copies = [(point, pin) for point in case.points for pin in pins]
    found = iter(solve(bench, program, case, options, f".ac lin 1 {frequency:.17g} {frequency:.17g}", copies))
    rows = []
    for _ in case.points:
        row = {}
        for excited in pins:
            for pin, value in next(found).items():
                row[f"g({pin},{excited})"] = value.real
                row[f"c({pin},{excited})"] = value.imag if pin == excited else -value.imag
        rows.append(row)
    return rows


def noises(bench, program, case, options):
    """Noise density of the current at one pin at 1 kHz and 1 GHz, in A^2/Hz."""
    pin = case.model.noisy
    rows = []
    for point in case.points:
        lines = [options, *devices(case, [(point, pin)]), f"h1 out 0 v{pin}0 1", f".noise v(out) v{pin}0 lin 2 1k 1g"]
        plots = bench.run(program, case.model, lines, case.celsius)
        values = next(plot["onoise_spectrum"] for plot in plots if "onoise_spectrum" in plot)
        rows.append({f"n({pin}) {f}": abs(value) ** 2 for f, value in zip(("1k", "1g"), values)})
    return rows


def measured(bench, measure, case):
    """The values of both programs, with the smallest tolerance at which ngspice finds them."""
    for least in case.model.abstols:
        try:
            theirs = measure(bench, "ngspice", case, tight(least))
        except Refused:
            if least == case.model.abstols[-1]:
                raise
            continue
        ours = measure(bench, "ohmic", case, tight(least))
        ours = [{name: row[name] for name in wanted} for row, wanted in zip(ours, theirs)]
        return ours, [ignore_rounding(*rows, least) for rows in zip(ours, theirs)]
    raise AssertionError("one of them returns")


def ignore_rounding(ours, theirs, least):
    """Take currents for equal that differ by less than the tolerance of ngspice."""
    return {
        name: ours[name] if name[0] == "i" and abs(value - ours[name]) < least else value
        for name, value in theirs.items()
    }


def compare_case(bench, case):
    """Return {kind: (error, where)} for a device at all bias points."""
    errors, refused = {}, []
    for measure in (currents, admittances, noises):
        if measure is noises and (case.model.ramps or not case.model.noisy):
            continue
        try:
            ours, theirs = measured(bench, measure, case)
        except Refused as reason:
            refused.append(f"{case}: {measure.__name__}: {reason}")
            continue
        found = worst_error(ours, theirs)
        if measure is admittances:
            least = {"g": case.model.least_conductance, "c": LEAST["c"]}
            errors |= matrix_error(ours, theirs, {kind: least[kind] for kind in ("g" if case.model.ramps else "gc")})
            found = {f"{kind} own": error for kind, error in found.items()}
        errors |= found
    return {kind: (error, f"{where}, {case}") for kind, (error, where) in errors.items()}, refused


def compare_points(bench, model, pool):
    keys = itertools.product(model.cards, model.sizes, model.polarities, TEMPERATURES)
    cases = [Case(model, *key) for key in keys]
    found = list(pool.map(lambda case: compare_case(bench, case), cases))
    order = {}
    for kind, error in merge(errors for errors, _ in found).items():
        order[kind] = error
    return order, [text for _, refused in found for text in refused], f"{len(cases)} devices"


def inverter(name, inp, out, load):
    lines = [f"n{kind}{name} {out} {inp} {rail} {rail} {kind}mos" for kind, rail in zip("np", ("0", "vdd"))]
    return [*lines, f"c{name} {out} 0 {load}"]


def cards(model):
    kinds = zip("np", model.pair, model.polarities)
    return [f".model {kind}mos {model.module} {text} {size} {model.cards[0]}" for kind, size, (text, _) in kinds]


def both(bench, model, lines):
    return [bench.run(program, model, [*cards(model), f"vdd vdd 0 {model.supply}", *lines]) for program in ("ohmic", "ngspice")]


def compare_inverter(bench, model, _):
    supply = model.supply
    sweep = [f"vin in 0 0", f".dc vin 0 {supply} {supply / 100:.12g}", ".options reltol=1e-6"]
    ours, theirs = (plots[0] for plots in both(bench, model, [*inverter(1, "in", "out", "10f"), *sweep]))
    axis = next(name for name in ours if "sweep" in name)
    theirs = theirs | {axis: next(values for name, values in theirs.items() if "sweep" in name)}
    pulse = [f"vin in 0 pulse(0 {supply} 0.2n 50p 50p 0.95n 2n)", ".options reltol=1e-5", ".tran 1p 4n 0 0.5p"]
    waves = (plots[-1] for plots in both(bench, model, [*inverter(1, "in", "out", "10f"), *pulse]))
    errors = {"v": shared_error(ours, theirs, axis, ["v(out)"]), "i": shared_error(ours, theirs, axis, ["i(vdd)"])}
    # Before the first edge nothing changes, but in ngspice PSP103 with charges leaves its
    # operating point by a third of a volt in the first step, and comes back.
    late = [{name: values[first_after(plot["time"], 0.19e-9) :] for name, values in plot.items()} for plot in waves]
    return errors | {"pulse": shared_error(*late, "time", ["v(out)"])}, [], ""


def first_after(times, start):
    return next(at for at, time in enumerate(times) if time >= start)


def compare_ring(bench, model, _):
    lines = [line for k in range(STAGES) for line in inverter(k, f"n{k}", f"n{(k + 1) % STAGES}", "1f")]
    lines += [".ic v(n0)=0", ".options reltol=1e-4", f".tran 2p {model.ring}n 0 {model.ring / 8:g}p"]
    waves = [oscillation(plots[-1]["time"], plots[-1]["v(n0)"]) for plots in both(bench, model, lines)]
    if None in waves:
        raise Refused("no oscillation")
    (f, swing, _), (f0, swing0, _) = waves
    return {"period": (abs(f0 / f - 1), f"{1e12 / f0:.3f} ps"), "swing": (abs(swing / swing0 - 1), "n0")}, [], ""


def on_axis(plot, axis):
    """Give the axis of a plot the same name in both programs, and real values."""
    name = next(name for name in plot if axis in name)
    return plot | {axis: [value.real for value in plot[name]]}


def compare_amplifier(bench, model, _):
    """Transfer curve, gain, input current and response to a pulse of one transistor."""
    stage = model.stage
    pins = {model.pins[0]: "out", model.pins[1]: "in"}
    circuit = [
        f".model amp {model.module} {model.polarities[0][0]} {stage.size} {model.cards[0]}",
        f"n1 {' '.join(pins.get(pin, '0') for pin in model.pins)} amp",
        f"vdd vdd 0 {stage.supply}",
        f"rl vdd out {stage.load}",
        "rg from in 50",
        ".options reltol=1e-6",
    ]
    low, high = stage.bias - stage.swing, stage.bias + stage.swing
    sweep = ["vin from 0 0", f".dc vin {low:.12g} {high:.12g} {stage.swing / 50:.12g}"]
    small = [f"vin from 0 dc {stage.bias} ac 1", ".ac dec 5 1k 100g"]
    pulse = [f"vin from 0 pulse({low:.12g} {high:.12g} 0.2n 50p 50p 0.95n 2n)", f".tran 1p 4n 0 {stage.step}p"]
    errors = {}
    for kind, lines, axis in (("v", sweep, "sweep"), ("ac", small, "frequency"), ("pulse", pulse, "time")):
        ours, theirs = (bench.run(program, model, [*circuit, *lines])[-1] for program in ("ohmic", "ngspice"))
        ours, theirs = (on_axis(plot, axis) for plot in (ours, theirs))
        errors[kind] = shared_error(ours, theirs, axis, ["v(out)", "v(in)"])
    return errors, [], ""


PARTS = {"points": compare_points, "inverter": compare_inverter, "ring": compare_ring, "amplifier": compare_amplifier}


def fits(part, model):
    return {"points": True, "amplifier": model.stage}.get(part, model.pair)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("sources", type=Path, help="folder with the models in Verilog-A")
    parser.add_argument("compiled", type=Path, help="folder with the .osdi files")
    parser.add_argument("--ohmic", default="target/release/ohmic")
    parser.add_argument("--only", choices=PARTS, action="append", help="only these parts")
    parser.add_argument("--model", action="append", help="only models with this in their name")
    parser.add_argument("--limit", type=float, default=1e-3, help="largest error (default %(default)s)")
    parser.add_argument("--jobs", type=int, default=4)
    args = parser.parse_args()
    ngspice = os.environ.get("NGSPICE") or shutil.which("ngspice")
    if not ngspice:
        sys.exit("ngspice is not installed: set NGSPICE")
    failed = 0
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(args.jobs) as pool:
        bench = Bench(args, {"ohmic": str(Path(args.ohmic).resolve()), "ngspice": ngspice}, folder)
        wanted = [name.lower() for name in args.model or [""]]
        models = [model for model in MODELS if any(name in model.name.lower() for name in wanted) and bench.has(model)]
        if not models:
            sys.exit("no model is in both folders")
        for part, model in itertools.product(args.only or PARTS, models):
            if not fits(part, model):
                continue
            try:
                errors, refused, count = PARTS[part](bench, model, pool)
            except Refused as reason:
                errors, refused, count = {}, [str(reason)], ""
            print(f"      {model.name} {part} {count}", flush=True)
            failed += not report(model.name, errors, args.limit)
            for text in refused:
                failed += 1
                print(f"FAIL  {text}", flush=True)
    print(f"{failed} failed")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
