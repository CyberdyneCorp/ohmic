//! Checks that every model must pass, whatever its equations.
//!
//! Each deck holds one element. The solution vector is random: these checks
//! need no solution of the circuit.

use ohmic_device::EvalContext;
use proptest::prelude::*;

use crate::circuit::{Circuit, Loads, Moment, STATIC, Solution};
use crate::deck::Deck;

/// Distance between the points of finite differences.
const STEP: f64 = 2e-5;
/// How much smaller the step is where the first one is too coarse.
const FINER: f64 = 100.0;

const DECKS: &[(&str, &str)] = &[
    ("resistor", "r1 a b 2k tc1=1m m=3"),
    ("wire", "r1 a b 0"),
    ("capacitor", "c1 a b 1n"),
    ("inductor", "l1 a b 1u"),
    ("coupled inductors", "l1 a b 1u\nl2 c d 4u\nk1 l1 l2 0.7"),
    ("voltage source", "v1 a b 3"),
    ("current source", "i1 a b 3"),
    ("vcvs", "e1 a b c d 3"),
    ("vccs", "g1 a b c d 3 m=2"),
    ("cccs", "v1 c d 1\nf1 a b v1 3"),
    ("ccvs", "v1 c d 1\nh1 a b v1 3"),
    ("switch", "s1 a b c d sw\n.model sw sw vt=0.3 vh=0.1 ron=2 roff=1k"),
    ("smooth switch", "s1 a b c d sw\n.model sw vswitch von=0.3 voff=-0.5 ron=2 roff=1k"),
    ("simple diode", "d1 a b dm\n.model dm d"),
    (
        "full diode",
        "d1 a b dm area=2 pj=3 m=2 temp=60
         .model dm d is=1e-13 n=1.3 rs=5 cjo=2p vj=0.8 m=0.4 tt=5n bv=3 ibv=1m nbv=1.5 isr=1e-10",
    ),
    (
        "diode with sidewall and knees",
        "d1 a b dm area=2 pj=3
         .model dm d is=1e-13 jsw=1e-14 ns=1.2 ikf=1m ikr=1u ikp=2m cjo=2p cjsw=1p mjsw=0.3 php=0.7 jtun=1e-12 jtunsw=1e-13 tlev=2 tlevc=1 cta=1m tt=1n",
    ),
    ("simple npn", "q1 a b c qm\n.model qm npn"),
    ("full npn", "q1 a b c d qm area=2 areab=3 areac=4 m=2 temp=50\n.model qm npn is=1e-15 bf=80 br=3 nf=1.02 nr=1.01 vaf=30 var=10 ikf=5m ikr=2m ise=1e-13 ne=1.6 isc=1e-13 nc=1.7 rb=200 rbm=30 rc=20 re=2 cje=1p cjc=2p cjs=3p mjs=0.4 xcjc=0.6 tf=0.3n xtf=3 vtf=2 itf=5m tr=10n iss=1e-15 xtb=1.2"),
    ("npn without least base resistance", "q1 a b c qm\n.model qm npn is=1e-15 rb=200 rbm=0 irb=10u ikf=1m"),
    ("npn with crowding", "q1 a b c qm\n.model qm npn is=1e-15 rb=200 rbm=30 irb=10u nkf=0.6 ikf=1m vaf=20 ibe=2e-15 ibc=3e-15"),
    ("npn with excess phase", "q1 a b c qm\n.model qm npn is=1e-15 tf=1n ptf=40 cje=1p re=3 xtf=2 itf=1m"),
    ("npn with quasi-saturation", "q1 a b c d qm m=2 area=3 temp=60\n.model qm npn is=1e-15 bf=50 rc=20 rb=30 rco=300 vo=2 gamma=1e-7 qco=1p quasimod=1 cjc=1p xcjc=0.5 cjs=1p tf=1n"),
    ("pnp with quasi-saturation", "q1 a b c qm\n.model qm pnp is=1e-15 rco=50 qco=1p"),
    ("full pnp", "q1 a b c d qm m=2\n.model qm pnp is=1e-15 bf=40 vaf=30 ikf=5m rb=200 rbm=30 rc=20 re=2 cje=1p cjc=2p cjs=3p mjs=0.4 iss=1e-14 xcjc=0.7 tf=1n tr=10n"),
    ("simple njf", "j1 a b c jm\n.model jm njf"),
    ("full njf", "j1 a b c jm area=2 m=2 temp=70\n.model jm njf vto=-1.5 beta=1m lambda=0.02 b=0.6 rd=20 rs=10 cgs=2p cgd=1p is=1e-13 n=1.1 bex=-1.5 tcv=2m xti=3"),
    ("simple parker", "j1 a b c jm\n.model jm njf level=2"),
    ("full parker", "j1 a b c jm area=2 m=2 temp=70\n.model jm njf level=2 vto=-1.5 beta=1m lambda=0.02 vst=0.06 mvst=0.1 mxi=0.2 xi=5 p=2.2 q=1.9 delta=2 lfgam=0.05 lfg1=0.01 lfg2=0.01 hfgam=0.03 hfeta=0.02 hfe1=0.01 taug=1u taud=1u ibd=1n rd=20 rs=10 cgs=2p cgd=1p cds=0.1p acgam=0.05 xc=0.2 is=1e-13 n=1.1"),
    ("full parker pjf", "j1 a b c jm\n.model jm pjf level=2 vto=-1.5 beta=1m lambda=0.02 vst=0.06 mvst=0.1 mxi=0.2 xi=5 p=2.2 q=1.9 delta=2 lfgam=0.05 lfg1=0.01 lfg2=0.01 hfgam=0.03 hfeta=0.02 hfe1=0.01 taug=1u taud=1u ibd=1n rd=20 rs=10 cgs=2p cgd=1p cds=0.1p acgam=0.05 xc=0.2 is=1e-13 n=1.1"),
    ("full pjf", "j1 a b c jm\n.model jm pjf vto=-1.5 beta=1m lambda=0.02 b=1.3 cgs=2p cgd=1p rs=10"),
    ("power nmos", "m1 a b c d mm w=0.1 l=2u\n.model mm nmos level=3 vto=2 kp=20u tox=100n uo=600 rd=1m rs=2m rg=14 rb=0.1 rds=400k n=1.2 tt=0.3u cbd=3n cgso=9n cgdo=2n is=1e-12"),
    ("simple nmf", "z1 a b c zm\n.model zm nmf"),
    ("full nmf", "z1 a b c zm area=2 m=2\n.model zm nmf vto=-1.3 beta=1m b=0.6 alpha=3 lambda=0.05 rd=20 rs=10 cgs=2p cgd=1p pb=0.8 is=1e-13"),
    ("full pmf", "z1 a b c zm\n.model zm pmf vto=-0.4 beta=1m b=0 lambda=0.02 cgs=2p cgd=1p rs=10"),
    ("simple mesa", "z1 a b c zm\n.model zm nmf level=2"),
    ("full mesa", "z1 a b c zm l=0.7u w=30u m=2 ts=60 td=80\n.model zm nmf level=2 vto=-0.5 zeta=0.8 tc=0.1 alpha=0.2 theta=0.01 rd=20 rs=10 rg=30 ri=5 rf=6 rsi=10 rdi=15 ks=0.05 vsg=0.4 ag=0.2 tvto=1m tlambda=900 teta0=2000 mu1=1.5 mu2=2 xtm0=0.5 xtm1=1 xtm2=1.5 tphib=0.2m tggr=0.02 rtc1=1m rtc2=2u"),
    ("full delta mesa", "z1 a b c zm l=0.7u w=30u ts=60\n.model zm nmf level=3 vto=-0.5 beta=6m du=4e-8 ndu=2e22 ndelta=5e24 tc=0.1 alpha=0.2 theta=0.01 rsi=10 rdi=15 rs=10 tvto=1m tlambda=900 teta0=2000 mu1=1.5 mu2=2 xtm0=0.5 xtm1=1 xtm2=1.5 tphib=0.2m tggr=0.02 rtc1=1m rtc2=2u"),
    ("full sheet mesa", "z1 a b c zm l=0.7u w=30u m=2\n.model zm nmf level=4 vto=-0.5 nmax=1.5e16 gamma=2.5 epsi=1e-10 cas=1.1 cbs=0.9 rsi=10 rdi=15 rd=20 rg=10 ag=0.1 tvto=1m tlambda=900 teta0=2000 mu1=1.5 mu2=2 xtm0=0.5 xtm1=1 xtm2=1.5 tphib=0.2m tggr=0.02 rtc1=1m rtc2=2u"),
    ("p-channel mesa", "z1 a b c zm\n.model zm pmf level=2 vto=-0.5 rs=10"),
    ("simple hfet", "z1 a b c zm\n.model zm nhfet"),
    ("full hfet", "z1 a b c zm l=0.7u w=30u m=2 dtemp=20\n.model zm nhfet level=5 gatemod=1 vt0=0.2 vt1=0.5 eta2=1.8 d2=0.15u vt2=0.1 a1=0.1 a2=0.2 ck2=0.1 cm2=0.1 cds=5f rd=20 rs=10 rg=30 ri=5 rf=6 rsi=10 rdi=15 kvto=0.5m kmu=1m klambda=1m"),
    ("simple hfet 2", "z1 a b c zm\n.model zm nhfet level=6"),
    ("full phfet 2", "z1 a b c zm l=0.7u w=30u\n.model zm phfet level=6 vt0=-0.2 vt1=-0.5 js=1e-3 n=2 ggr=20 del=0.05 cf=5f eta2=1.8 d2=0.15u rsi=10 rdi=15 rd=10 rs=8 knmax=1e13"),
    ("simple gasfet", "b1 a b c bm\n.model bm gasfet"),
    ("full curtice", "b1 a b c bm area=2 m=2 temp=70\n.model bm gasfet level=1 vto=-1.3 beta=1m alpha=3 lambda=0.05 vbi=0.8 m=0.4 fc=0.6 rd=20 rs=10 rg=5 cgs=2p cgd=1p cds=0.1p is=1e-13 n=1.1 eg=1.3 xti=2 vtotc=-1m betatce=-0.3 trd1=1m trs1=2m trg1=3m"),
    ("late curtice", "b1 a b c bm\n.model bm gasfet vto=-1.3 beta=1m tau=5p cgs=1p"),
    ("full statz gasfet", "b1 a b c bm area=2 m=2 temp=70\n.model bm gasfet level=2 vto=-1.3 beta=1m b=0.6 alpha=3 lambda=0.05 vbi=0.8 vdelta=0.3 vmax=0.4 m=0.4 rd=20 rs=10 rg=5 cgs=2p cgd=1p cds=0.1p is=1e-13 n=1.1 eg=1.3 xti=2 vtotc=-1m betatce=-0.3 trd1=1m trs1=2m trg1=3m"),
    ("full tom", "b1 a b c bm area=2 m=2 temp=70\n.model bm gasfet level=3 vto=-1.3 beta=1m alpha=3 q=2.2 gamma=0.05 delta=0.2 btrk=1m dvt=0.05 dvtt=0.02 vbi=0.8 rd=20 rs=10 rg=5 cgs=2p cgd=1p cds=0.1p is=1e-13 n=1.1 eg=1.3 xti=2 vtotc=-1m betatce=-0.3 trd1=1m trs1=2m trg1=3m"),
    ("full tom2", "b1 a b c bm area=2 m=2 temp=70\n.model bm gasfet level=5 vto=-0.7 beta=1m alpha=3 q=2.2 gamma=0.05 delta=0.2 ng=1.5 nd=0.2 vbi=0.8 alphatce=0.1 gammatc=1m cgstce=1m cgdtce=2m vbitc=-1m rd=20 rs=10 rg=5 cgs=2p cgd=1p cds=0.1p is=1e-13 n=1.1 eg=1.3 xti=2 vtotc=-1m betatce=-0.3 trd1=1m trs1=2m trg1=3m"),
    ("full parker gasfet", "b1 a b c bm area=2 m=2 temp=70\n.model bm gasfet level=4 vto=-1.5 beta=1m lambda=0.02 vst=0.06 mvst=0.1 mxi=0.2 xi=5 p=2.2 q=1.9 delta=2 lfgam=0.05 lfg1=0.01 lfg2=0.01 hfgam=0.03 hfeta=0.02 hfe1=0.01 taug=1u taud=1u ibd=1n acgam=0.05 xc=0.2 rd=20 rs=10 rg=5 cgs=2p cgd=1p cds=0.1p is=1e-13 n=1.1 eg=1.3 xti=2 vtotc=-1m betatce=-0.3 trd1=1m trs1=2m trg1=3m"),
    ("simple igbt", "z1 a b c zm\n.model zm nigbt"),
    ("low igbt", "z1 a b c zm area=0.2 agd=0.08 m=2 temp=70\n.model zm nigbt vt=0.2 kf=1.3 theta=0.1 vtd=0.5 tau=0.5u wb=80u jsne=1e-12 nb=1e14 bvf=0.02 bvn=3"),
    ("simple nmos", "m1 a b c d mm\n.model mm nmos vto=0.6"),
    ("full nmos", "m1 a b c d mm w=20u l=2u ad=40p as=30p pd=20u ps=15u m=2 temp=80\n.model mm nmos vto=0.7 kp=50u gamma=0.5 phi=0.7 lambda=0.03 rd=30 rs=20 tox=20n cgso=0.2n cgdo=0.3n cgbo=0.1n cj=0.2m cjsw=0.3n js=1u ld=0.1u"),
    ("full pmos", "m1 a b c d mm w=20u l=2u ad=40p as=30p\n.model mm pmos vto=-0.7 gamma=0.5 lambda=0.03 tox=20n nsub=1e16 rsh=10 cbd=0.1p cbs=0.2p cgso=0.2n"),
    ("simple level 2", "m1 a b c d mm\n.model mm nmos level=2 vto=0.6"),
    ("doped level 2", "m1 a b c d mm w=20u l=2u ad=40p as=30p m=2 temp=80\n.model mm nmos level=2 vto=0.7 nsub=1e16 tox=30n ucrit=1e4 uexp=0.2 delta=1 xj=0.3u nfs=2e11 rd=30 rs=20 cgso=0.2n cgdo=0.3n cgbo=0.1n cj=0.2m cjsw=0.3n"),
    ("fast level 2", "m1 a b c d mm w=20u l=2u\n.model mm pmos level=2 vto=-0.5 nsub=1e16 tox=30n ucrit=1e4 uexp=0.2 vmax=5e4 neff=2 xj=0.3u nfs=1e11 rsh=10"),
    ("simple level 3", "m1 a b c d mm\n.model mm nmos level=3 vto=0.6"),
    ("doped level 3", "m1 a b c d mm w=20u l=2u ad=40p as=30p m=2 temp=80\n.model mm nmos level=3 vto=0.7 nsub=1e16 tox=30n theta=0.1 eta=0.05 kappa=0.5 delta=1 xj=0.3u nfs=2e11 rd=30 rs=20 cgso=0.2n cgdo=0.3n cgbo=0.1n cj=0.2m cjsw=0.3n"),
    ("fast level 3", "m1 a b c d mm w=20u l=2u\n.model mm pmos level=3 vto=-0.5 nsub=1e16 tox=30n theta=0.05 vmax=5e4 eta=0.02 xj=0.3u nfs=1e11 rsh=10"),
    ("simple level 6", "m1 a b c d mm\n.model mm nmos level=6 vto=0.6"),
    ("doped level 6", "m1 a b c d mm w=20u l=2u ad=40p as=30p m=2 temp=80\n.model mm nmos level=6 nsub=1e16 tox=30n kv=1.2 nv=0.7 nc=1.3 gamma1=0.05 sigma=0.02 lambda0=0.05 lambda1=0.01 rd=30 rs=20 cgso=0.2n cgdo=0.3n cgbo=0.1n cj=0.2m cjsw=0.3n"),
    ("full level 6 pmos", "m1 a b c d mm w=20u l=2u\n.model mm pmos level=6 vto=-0.5 gamma=0.4 kc=30u nc=1.8 nv=1 kv=0.6 lambda=0.03 tox=20n rsh=10"),
    ("simple vdmos", "m1 a b c mm\n.model mm vdmosn vto=0.6"),
    ("sharp vdmos", "m1 a b c mm\n.model mm vdmosn vto=0.6 ksubthres=0 lambda=0.3 a=0"),
    ("full vdmos", "m1 a b c mm m=2 temp=70\n.model mm vdmosn vto=0.6 kp=2 lambda=0.02 theta=0.1 mtriode=0.7 subshift=0.1 ksubthres=0.2 rd=0.2 rs=0.1 rg=3 rb=0.3 rds=1k rq=1 vq=2 cgs=1n cgdmax=2n cgdmin=0.1n a=0.4 cjo=1n vj=0.7 m=0.4 is=1p n=1.2 bv=3 ibv=1m nbv=2 tt=10n tcvth=-2m texp0=1.2 trs1=2m trg1=1m trb1=3m tksubthres1=1m"),
    ("full p-channel vdmos", "m1 a b c mm m=2 temp=70\n.model mm vdmosp vto=-0.6 kp=2 lambda=0.02 theta=0.1 mtriode=1.5 rd=0.2 rs=0.1 rg=3 rb=0.3 rq=1 vq=2 a=0.4 cjo=1n vj=0.7 is=1p bv=3 ibv=1m tt=10n vp=0.2 tcvth=2m"),
    ("hot vdmos", "m1 a b c d e mm thermal\n.model mm vdmosn vto=0.6 kp=2 rthjc=2 cthj=1m"),
    ("hot p-channel vdmos", "m1 a b c d e mm thermal m=2\n.model mm vdmosp vto=-0.6 kp=2 lambda=0.02 theta=0.1 ksubthres=0.2 rd=0.2 rs=0.1 rg=3 rb=0.3 rds=10 rq=1 vq=2 tt=10n vp=0.2 bv=3 ibv=1m nbv=2 tcvth=2m trs1=2m trd1=3m trg2=1u trb1=3m tksubthres1=1m rthjc=2 cthj=1m rthca=10"),
    ("simple vbic", "q1 a b c qm\n.model qm npn level=4"),
    ("full vbic", "q1 a b c d qm area=2 m=2 temp=50\n.model qm npn level=4 is=1e-15 nf=1.02 nr=1.01 isrr=1.3 ibei=1e-17 iben=1e-14 wbe=0.7 ibci=1e-16 ibcn=1e-14 isp=1e-15 wsp=0.6 ibeip=1e-17 ibenp=1e-15 ibcip=1e-17 ibcnp=1e-15 vef=20 ver=5 ikf=1m ikr=2m ikp=0.5m rcx=5 rci=50 vo=2 gamm=1e-11 hrcf=1.5 rbx=20 rbi=80 re=2 rs=30 rbp=60 cje=1p cjc=2p cjep=1p cjcp=2p cbeo=0.1p cbco=0.2p ccso=0.1p qco=0.1p tf=0.1n qtf=0.5 xtf=3 vtf=2 itf=5m tr=1n avc1=1 avc2=15 vbbe=4 ajc=0.2"),
    ("full pnp vbic", "q1 a b c d qm\n.model qm pnp level=9 is=1e-15 nf=1.02 nr=1.01 isrr=1.3 ibei=1e-17 iben=1e-14 wbe=0.7 ibci=1e-16 ibcn=1e-14 isp=1e-15 wsp=0.6 ibeip=1e-17 ibenp=1e-15 ibcip=1e-17 ibcnp=1e-15 vef=20 ver=5 ikf=1m ikr=2m ikp=0.5m rcx=5 rci=50 vo=2 gamm=1e-11 hrcf=0 rbx=20 rbi=80 re=2 rs=30 rbp=60 cje=1p cjc=2p cjep=1p cjcp=2p cbeo=0.1p cbco=0.2p ccso=0.1p qco=0.1p tf=0.1n qtf=0.5 xtf=3 vtf=2 itf=5m tr=1n avc1=1 avc2=15 vbbe=4 aje=0.1 qbm=1 nkf=0.4 td=0.1n"),
    ("simple hot vbic", "q1 a b c d e qm\n.model qm npn level=4 is=1e-15 rth=100 cth=1n"),
    ("hot vbic", "q1 a b c d e qm area=2\n.model qm npn level=4 is=1e-15 nf=1.02 nr=1.01 isrr=1.3 ibei=1e-17 iben=1e-14 wbe=0.7 ibci=1e-16 ibcn=1e-14 isp=1e-15 wsp=0.6 ibeip=1e-17 ibenp=1e-15 ibcip=1e-17 ibcnp=1e-15 vef=20 ver=5 ikf=1m ikr=2m ikp=0.5m rcx=5 rci=50 vo=2 gamm=1e-11 hrcf=1.5 rbx=20 rbi=80 re=2 rs=30 rbp=60 cje=1p cjc=2p cjep=1p cjcp=2p cbeo=0.1p cbco=0.2p ccso=0.1p qco=0.1p tf=0.1n qtf=0.5 xtf=3 vtf=2 itf=5m tr=1n avc1=1 avc2=15 vbbe=4 ajc=0.2 td=0.1n rth=100 cth=1n xre=1 xrbi=1 xrci=1 xrs=1 xrcx=1 xrbx=1 xrbp=1 xvo=1 tnf=1e-4 tavc=1m xikf=1 xisr=1 dear=0.1 tvbbe1=1m tnbbe=1m"),
    ("hot pnp vbic", "q1 a b c d e qm\n.model qm pnp level=4 is=1e-15 nf=1.02 nr=1.01 isrr=1.3 ibei=1e-17 iben=1e-14 wbe=0.7 ibci=1e-16 ibcn=1e-14 isp=1e-15 wsp=0.6 ibeip=1e-17 ibenp=1e-15 ibcip=1e-17 ibcnp=1e-15 vef=20 ver=5 ikf=1m ikr=2m ikp=0.5m rcx=5 rci=50 vo=2 gamm=1e-11 hrcf=1.5 rbx=20 rbi=80 re=2 rs=30 rbp=60 cje=1p cjc=2p cjep=1p cjcp=2p cbeo=0.1p cbco=0.2p ccso=0.1p qco=0.1p tf=0.1n qtf=0.5 xtf=3 vtf=2 itf=5m tr=1n avc1=1 avc2=15 vbbe=4 ajc=0.2 rth=100 cth=1n xre=1 xrbi=1 xrci=1"),
];

fn text(name: &str) -> String {
    let found = DECKS.iter().find(|(known, _)| *known == name).unwrap();
    found.1.to_owned()
}

/// A generator of bias points: mostly around the junctions, sometimes far away.
fn voltage() -> impl Strategy<Value = f64> {
    prop_oneof![4 => -1.0..1.0f64, 2 => -5.0..5.0f64, 1 => Just(0.0)]
}

/// One solution vector for a circuit of any size used here.
fn bias() -> impl Strategy<Value = Vec<f64>> {
    prop::collection::vec(voltage(), 12)
}

fn solution(circuit: &Circuit, bias: &[f64]) -> Vec<f64> {
    let mut x: Vec<f64> = bias.iter().copied().cycle().take(circuit.size()).collect();
    x[0] = 0.0;
    x
}

/// Finite differences by one unknown.
struct Differences {
    /// Fourth-order central differences of `f` and `q`, by row.
    slopes: [Vec<f64>; 2],
    /// How far they can be off because a derivative has a corner within their
    /// reach, such as where an exponential goes on as a straight line. There
    /// the entry of the matrix bends, and its second difference bounds the
    /// error. Elsewhere this is below the tolerance.
    bends: [Vec<f64>; 2],
}

fn difference(
    circuit: &Circuit,
    x: &[f64],
    state: &[f64],
    column: usize,
    step: f64,
) -> Differences {
    let at = |factor: f64| {
        let mut moved = x.to_vec();
        moved[column] += factor * step;
        // One time step away from `x`: only so do all charges have a derivative.
        let cx = EvalContext { accepted: Some(state), ..circuit.context(&moved, state, STATIC) };
        circuit.evaluate(&cx)
    };
    let points = [at(-2.0), at(-1.0), at(0.0), at(1.0), at(2.0)];
    let by_row = |value: &dyn Fn([&Loads; 5], usize) -> f64| -> Vec<f64> {
        (0..x.len()).map(|row| value(points.each_ref(), row)).collect()
    };
    let slope = |v: [f64; 5]| (v[0] - 8.0 * v[1] + 8.0 * v[3] - v[4]) / (12.0 * step);
    let bend = |v: [f64; 5]| (v[0] - 2.0 * v[2] + v[4]).abs();
    Differences {
        slopes: [
            by_row(&|loads, row| slope(loads.map(|loads| loads.f[row]))),
            by_row(&|loads, row| slope(loads.map(|loads| loads.q[row]))),
        ],
        bends: [
            by_row(&|loads, row| bend(loads.map(|loads| loads.g[row][column]))),
            by_row(&|loads, row| bend(loads.map(|loads| loads.c[row][column]))),
        ],
    }
}

/// Compares the matrices with finite differences, for every row and column:
/// a derivative that has no matrix entry is caught as well.
fn derivatives_match(circuit: &Circuit, x: &[f64]) -> Result<(), TestCaseError> {
    let state = circuit.settle(x, STATIC).expect("limiting never ends at a fixed bias");
    let here = circuit.load(x, &state, STATIC);
    prop_assert!(!here.limited);
    for column in 1..x.len() {
        // Far below its threshold a transistor saturates within microvolts,
        // which only the finer step resolves. A wrong derivative fails both.
        column_matches(circuit, x, &state, &here, column, STEP)
            .or_else(|_| column_matches(circuit, x, &state, &here, column, STEP / FINER))?;
    }
    Ok(())
}

/// Compares one column of the matrices with finite differences over `step`.
fn column_matches(
    circuit: &Circuit,
    x: &[f64],
    state: &[f64],
    here: &Loads,
    column: usize,
    step: f64,
) -> Result<(), TestCaseError> {
    let Differences { slopes, bends } = difference(circuit, x, state, column, step);
    for row in 1..x.len() {
        let pairs = [("f", &here.g[row], here.f[row]), ("q", &here.c[row], here.q[row])];
        for (at, (what, line, value)) in pairs.into_iter().enumerate() {
            let (exact, estimate) = (line[column], slopes[at][row]);
            let largest = line.iter().fold(0.0, |most: f64, v| most.max(v.abs()));
            // Cancellation in the difference, plus corners within its reach.
            let allowed = 1e-14 * value.abs() / step + 1e-5 * largest + bends[at][row] + 1e-28;
            prop_assert!(
                (exact - estimate).abs() <= allowed,
                "d{what}[{}]/dx[{}] = {exact:e}, but differences give {estimate:e} at {x:?}",
                circuit.topology.unknowns[row].name,
                circuit.topology.unknowns[column].name,
            );
        }
    }
    Ok(())
}

/// Control voltages between c and d at which the switch of the decks moves.
const SWITCHING: [f64; 2] = [0.2, 0.4];

/// Moves the control of the switch out of reach of a jump of the current,
/// where there is no derivative to compare with.
fn avoid_jumps(circuit: &Circuit, x: &mut [f64]) {
    let [c, d] = ["c", "d"].map(|name| circuit.index(name));
    for level in SWITCHING {
        if (x[c] - x[d] - level).abs() < 3.0 * STEP {
            x[c] += 6.0 * STEP;
        }
    }
}

/// The currents, charges and matrix columns of a device sum to zero over the nodes.
fn conserves(circuit: &Circuit, x: &[f64], moment: Moment) -> Result<(), TestCaseError> {
    let state = vec![0.0; circuit.topology.states];
    let first = circuit.load(x, &state, Moment { first_iteration: true, ..moment });
    for loads in [circuit.load(x, &first.state, moment), first] {
        for values in [&loads.f, &loads.q] {
            let nodes = circuit.conserving();
            let sum: f64 = nodes.iter().map(|&row| values[row]).sum();
            let size: f64 = nodes.iter().map(|&row| values[row].abs()).sum();
            prop_assert!(sum.abs() <= 1e-12 * size, "{sum:e} is left of {size:e} at {x:?}");
        }
    }
    Ok(())
}

/// While a device limits, it must return the tangent at the voltage it chose:
/// two evaluations from the same state differ by exactly the matrix times the step.
fn limiting_is_affine(circuit: &Circuit, x: &[f64], y: &[f64]) -> Result<(), TestCaseError> {
    let state = vec![0.0; circuit.topology.states];
    let first = Moment { first_iteration: true, ..STATIC };
    let (at_x, at_y) = (circuit.load(x, &state, first), circuit.load(y, &state, first));
    for row in 1..x.len() {
        for (from, to, matrix) in [(&at_x.f, &at_y.f, &at_x.g), (&at_x.q, &at_y.q, &at_x.c)] {
            let terms = (1..x.len()).map(|column| matrix[row][column] * (y[column] - x[column]));
            // The device chose voltages of about one volt, whose parts cancel in
            // the values at small ones.
            let chosen: f64 = matrix[row].iter().map(|slope| slope.abs()).sum();
            let (mut expected, mut size) = (from[row], from[row].abs() + to[row].abs() + chosen);
            for term in terms {
                expected += term;
                size += term.abs();
            }
            prop_assert!((to[row] - expected).abs() <= 1e-12 * size, "row {row}: {x:?} to {y:?}");
        }
    }
    Ok(())
}

/// The matrix of a linear device is the same everywhere, and it needs no state.
#[test]
fn only_linear_devices_say_that_they_are() {
    const LINEAR: [&str; 11] = [
        "resistor",
        "wire",
        "capacitor",
        "inductor",
        "coupled inductors",
        "voltage source",
        "current source",
        "vcvs",
        "vccs",
        "cccs",
        "ccvs",
    ];
    for (name, _) in DECKS {
        let circuit = Circuit::new(&text(name));
        assert_eq!(circuit.is_linear(), LINEAR.contains(name), "{name}");
        if circuit.is_linear() {
            assert_eq!(circuit.topology.states, 0, "{name}");
            let far = solution(&circuit, &[0.7, -40.0, 3.0]);
            let [near, far] =
                [vec![0.0; circuit.size()], far].map(|x| circuit.load(&x, &[], STATIC));
            assert_eq!((&near.g, &near.c), (&far.g, &far.c), "{name}");
            // Without sources nothing may be left when all unknowns are zero.
            if circuit.devices.iter().all(|batch| batch.is_proportional()) {
                let is_zero = |sums: &[f64]| sums.iter().all(|&sum| sum == 0.0);
                assert!(is_zero(&near.f) && is_zero(&near.q), "{name}");
            }
        }
    }
}

fn check(name: &str) {
    let circuit = Circuit::new(&text(name));
    // The resistance of the base, also that of an IGBT, of a drain in quasi-saturation and of a hot
    // lead multiplies an unlimited voltage, and so does a smooth switch; their
    // products are not affine. A temperature rise is not held only when it is
    // the first guess, zero, which the bias points often have.
    let affine = !["smooth switch", "simple igbt", "low igbt"].contains(&name)
        && !["rb=", "rbi=", "rq=", "rth="].iter().any(|parameter| text(name).contains(parameter));
    let config = ProptestConfig { cases: 300, failure_persistence: None, ..Default::default() };
    proptest!(config, |(first in bias(), second in bias())| {
        let (mut x, y) = (solution(&circuit, &first), solution(&circuit, &second));
        if name == "switch" {
            avoid_jumps(&circuit, &mut x);
        }
        derivatives_match(&circuit, &x)?;
        conserves(&circuit, &x, STATIC)?;
        if affine {
            limiting_is_affine(&circuit, &x, &y)?;
        }
    });
}

#[test]
fn corners_within_reach_of_a_difference_are_no_mistakes() {
    // At this bias the exponential of the inner junction starts its tangent.
    let circuit = Circuit::new(&text("full diode"));
    let x = [0.0, 0.0, -1.519_844_025_874_643_5, 4.078_324_756_014_592_5];
    derivatives_match(&circuit, &x).unwrap();
    // The channel saturates at 22 microvolts, and the bias is just inside.
    let circuit = Circuit::new(&text("simple vdmos"));
    let x = [0.0, 0.241_641_455_633_914_23, 0.0, 0.241_663_006_821_808_94];
    derivatives_match(&circuit, &x).unwrap();
    let circuit = Circuit::new(&text("switch"));
    for level in SWITCHING {
        let mut x = [0.0, 1.0, 0.0, level + 0.5 * STEP, 0.0];
        avoid_jumps(&circuit, &mut x);
        derivatives_match(&circuit, &x).unwrap();
    }
}

/// The random points above seldom reach the voltages at which an IGBT works.
#[test]
fn derivatives_of_an_igbt_at_work() {
    for (celsius, model) in [(27.0, ""), (125.0, "bvf=0.4"), (-40.0, "tau=0.3u jsne=1e-12")] {
        let circuit = Circuit::at(&format!("z1 a b 0 zm\n.model zm nigbt {model}"), celsius);
        let places = ["a", "b", "z1#emitter", "z1#base"].map(|name| circuit.index(name));
        for [vce, vge, vbe, vds] in [
            [1.4, 15.0, 1.3, 0.55],
            [10.0, 9.0, 9.5, 8.8],
            [300.0, 12.0, 299.0, 298.3],
            [600.0, 6.0, 599.9, 599.3],
            [900.0, -5.0, 900.0, 899.7],
            [3000.0, 0.0, 3000.0, 2999.5],
            [-20.0, 10.0, -20.0, 0.0],
        ] {
            let mut x = vec![0.0; circuit.size()];
            for (place, value) in places.into_iter().zip([vce, vge, vbe, vds]) {
                x[place] = value;
            }
            derivatives_match(&circuit, &x).unwrap();
            conserves(&circuit, &x, STATIC).unwrap();
        }
    }
}

/// Values stay finite at any bias, from any earlier bias.
fn stays_finite(name: &str) {
    const EXTREMES: [f64; 9] = [-1e6, -1e3, -50.0, -1.0, 0.0, 1.0, 50.0, 1e3, 1e6];
    for celsius in [-55.0, 27.0, 175.0] {
        let circuit = Circuit::at(&text(name), celsius);
        let mut state = vec![0.0; circuit.topology.states];
        let mut moment = Moment { first_iteration: true, ..STATIC };
        for seed in 0..1000usize {
            let mut digits = seed.wrapping_mul(2_654_435_761);
            let x: Vec<f64> = (0..circuit.size())
                .map(|at| {
                    digits = digits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(at + 1);
                    if at == 0 { 0.0 } else { EXTREMES[(digits >> 33) % EXTREMES.len()] }
                })
                .collect();
            let loads = circuit.load(&x, &state, moment);
            moment.first_iteration = false;
            let matrices = loads.g.iter().chain(&loads.c).flatten();
            let all = loads.f.iter().chain(&loads.q).chain(&loads.state).chain(matrices);
            for value in all {
                assert!(value.is_finite(), "{name}: {value} at {x:?} from {state:?}");
            }
            // Noise evaluates without limiting.
            for source in circuit.noise_sources(&Solution { x, state }) {
                assert!(source.white.is_finite() && source.flicker.is_finite(), "{source:?}");
            }
            state = loads.state;
        }
    }
}

macro_rules! conformance {
    ($($test:ident: $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                check($name);
                stays_finite($name);
            }
        )*

        #[test]
        fn every_deck_is_checked() {
            let checked = [$($name),*];
            assert_eq!(checked.len(), DECKS.len());
            for (name, _) in DECKS {
                assert!(checked.contains(name), "{name}");
                assert!(!Deck::parse(&text(name)).elements.is_empty());
            }
        }
    };
}

conformance! {
    resistor: "resistor",
    wire: "wire",
    capacitor: "capacitor",
    inductor: "inductor",
    coupled_inductors: "coupled inductors",
    voltage_source: "voltage source",
    current_source: "current source",
    vcvs: "vcvs",
    vccs: "vccs",
    cccs: "cccs",
    ccvs: "ccvs",
    switch: "switch",
    smooth_switch: "smooth switch",
    simple_diode: "simple diode",
    full_diode: "full diode",
    diode_with_sidewall_and_knees: "diode with sidewall and knees",
    simple_npn: "simple npn",
    full_npn: "full npn",
    npn_without_least_base_resistance: "npn without least base resistance",
    npn_with_crowding: "npn with crowding",
    npn_with_quasi_saturation: "npn with quasi-saturation",
    pnp_with_quasi_saturation: "pnp with quasi-saturation",
    npn_with_excess_phase: "npn with excess phase",
    full_pnp: "full pnp",
    simple_njf: "simple njf",
    full_njf: "full njf",
    simple_parker: "simple parker",
    full_parker: "full parker",
    full_parker_pjf: "full parker pjf",
    full_pjf: "full pjf",
    power_nmos: "power nmos",
    simple_nmf: "simple nmf",
    simple_mesa: "simple mesa",
    full_mesa: "full mesa",
    full_delta_mesa: "full delta mesa",
    full_sheet_mesa: "full sheet mesa",
    p_channel_mesa: "p-channel mesa",
    simple_hfet: "simple hfet",
    full_hfet: "full hfet",
    simple_hfet_2: "simple hfet 2",
    full_phfet_2: "full phfet 2",
    full_nmf: "full nmf",
    full_pmf: "full pmf",
    simple_gasfet: "simple gasfet",
    full_curtice: "full curtice",
    late_curtice: "late curtice",
    full_statz_gasfet: "full statz gasfet",
    full_tom: "full tom",
    full_tom2: "full tom2",
    full_parker_gasfet: "full parker gasfet",
    simple_igbt: "simple igbt",
    low_igbt: "low igbt",
    simple_nmos: "simple nmos",
    full_nmos: "full nmos",
    full_pmos: "full pmos",
    simple_level_2: "simple level 2",
    doped_level_2: "doped level 2",
    fast_level_2: "fast level 2",
    simple_level_3: "simple level 3",
    doped_level_3: "doped level 3",
    fast_level_3: "fast level 3",
    simple_level_6: "simple level 6",
    doped_level_6: "doped level 6",
    full_level_6_pmos: "full level 6 pmos",
    simple_vdmos: "simple vdmos",
    sharp_vdmos: "sharp vdmos",
    full_vdmos: "full vdmos",
    full_p_channel_vdmos: "full p-channel vdmos",
    hot_vdmos: "hot vdmos",
    hot_p_channel_vdmos: "hot p-channel vdmos",
    simple_vbic: "simple vbic",
    full_vbic: "full vbic",
    full_pnp_vbic: "full pnp vbic",
    simple_hot_vbic: "simple hot vbic",
    hot_vbic: "hot vbic",
    hot_pnp_vbic: "hot pnp vbic",
}
