//! The parameters that only BSIMDD 2.1 and BSIMFD 2.1 have, or with another
//! meaning than in BSIMSOI 4.4.
//!
//! Names, units and defaults are those of `b3soidd.c` and `b3soiddset.c` of
//! BSIMDD 2.1 of the UC Berkeley BSIM Research Group, and changed; see
//! `NOTICE.md`.

use crate::common::parameter_table;

parameter_table! {
    given ();
    plain {
        adice0 = 1.0;
        xbjt = 2.0;
        xdif = 2.0;
        xrec = 20.0;
        xtun = 0.0;
    }
    scaled (_c) {
        vbsa = 0.0;
        delp = 0.02;
        kb1 = 1.0;
        kb3 = 1.0;
        dvbd0 = 0.0;
        dvbd1 = 0.0;
        abp = 1.0;
        mxc = -0.9;
        aii = 0.0;
        bii = 0.0;
        cii = 0.0;
        dii = -1.0;
        alpha0 = 0.0;
        alpha1 = 1.0;
        beta0 = 30.0;
        ntun = 10.0;
        ndiode = 1.0;
        isbjt = 1e-6;
        isdif = 0.0;
        isrec = 1e-5;
        istun = 0.0;
        edl = 2e-6;
        kbjt1 = 0.0;
    }
}
