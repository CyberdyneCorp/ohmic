v {xschem version=3.4.4 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
T {Amplifier with a current mirror as its load} -120 -270 0 0 0.4 0.4 {}
N 40 -200 260 -200 {lab=VDD}
N 60 -200 60 -130 {lab=VDD}
N 60 -130 80 -130 {lab=VDD}
N 80 -200 80 -160 {lab=VDD}
N 240 -200 240 -160 {lab=VDD}
N 260 -200 260 -130 {lab=VDD}
N 240 -130 260 -130 {lab=VDD}
N 120 -130 200 -130 {lab=BIAS}
N 80 -100 80 -60 {lab=BIAS}
N 80 -80 140 -80 {lab=BIAS}
N 140 -130 140 -80 {lab=BIAS}
N 240 -100 240 -60 {lab=OUT}
N 240 -80 320 -80 {lab=OUT}
N 240 -30 260 -30 {lab=0}
N 260 -30 260 0 {lab=0}
N 240 0 260 0 {lab=0}
C {devices/lab_pin.sym} 40 -200 0 0 {name=p1 lab=VDD}
C {devices/lab_pin.sym} 200 -30 0 0 {name=p2 lab=IN}
C {devices/lab_wire.sym} 300 -80 0 0 {name=p3 lab=OUT}
C {devices/lab_wire.sym} 180 -130 0 0 {name=p4 lab=BIAS}
C {devices/pmos4.sym} 100 -130 0 1 {name=M1 model=pch w=20u l=1u m=1}
C {devices/pmos4.sym} 220 -130 0 0 {name=M2 model=pch w=20u l=1u m=1}
C {devices/nmos4.sym} 220 -30 0 0 {name=M3 model=nch w=10u l=1u m=1}
C {devices/isource.sym} 80 -30 0 0 {name=I1 value=20u}
C {devices/ammeter.sym} 320 -50 0 0 {name=Vload savecurrent=false}
C {devices/capa.sym} 320 10 0 0 {name=C1 m=1 value=1p}
C {devices/vsource.sym} -100 -170 0 0 {name=V1 value=1.8}
C {devices/lab_pin.sym} -100 -200 0 0 {name=p5 lab=VDD}
C {devices/vsource.sym} -100 -30 0 0 {name=V2 value=0.59}
C {devices/lab_pin.sym} -100 -60 0 0 {name=p6 lab=IN}
C {devices/gnd.sym} -100 -140 0 0 {name=l1 lab=0}
C {devices/gnd.sym} -100 0 0 0 {name=l2 lab=0}
C {devices/gnd.sym} 80 0 0 0 {name=l3 lab=0}
C {devices/gnd.sym} 240 0 0 0 {name=l4 lab=0}
C {devices/gnd.sym} 320 40 0 0 {name=l5 lab=0}
C {devices/code_shown.sym} -120 100 0 0 {name=MODELS only_toplevel=true value="
.model nch nmos(vto=0.45 kp=200u lambda=0.05)
.model pch pmos(vto=-0.45 kp=80u lambda=0.08)
"}
C {devices/code_shown.sym} 160 100 0 0 {name=ANALYSES only_toplevel=true value="
.option savecurrents
.save all @m3[gm]
.op
.dc V2 0.5 0.7 1m
.meas dc middle when v(out)=0.9
.meas dc slope deriv v(out) when v(out)=0.9
"}
