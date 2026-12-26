# Origin and terms of the BSIM models

The BSIM3 and BSIM4 models were developed by the **BSIM Research Group of the University of
California, Berkeley**. This crate acknowledges that work, as its terms ask.

The equations in this crate are derived from Berkeley's C code, in the copy that ngspice 47
distributes. **They were changed**: rewritten in Rust, divided into functions, with derivatives by
dual numbers in place of the written ones, and with several versions in one place. Berkeley and the
ngspice team have not checked the result, and errors in it are not theirs. No other code of ngspice
is used.

| Version | Copyright notice of the original | Terms |
| --- | --- | --- |
| BSIM4 4.8.3 | Copyright (c) 2025 University of California. Project Directors: Prof. Sayeef Salahuddin and Prof. Chenming Hu. [Developers](https://www.bsim.berkeley.edu/models/bsim4/auth_bsim4/) | [Educational Community License 2.0](LICENSES/ECL-2.0.txt) |
| BSIM4 4.7.0 and 4.6.5 | Copyright 2006 Regents of the University of California. All rights reserved. Weidong Liu, Xuemei Xi, Mohan Dunga, Wenwei Yang, Tanvir Morshed, Darsen Lu, Ali Niknejad, Chenming Hu | [Terms of BSIM4](LICENSES/B4TERMS_OF_USE) |
| BSIM4 4.5.0 | Copyright 2005 Regents of the University of California. All rights reserved. Weidong Liu, Xuemei Xi, Mohan Dunga, Ali Niknejad, Chenming Hu | [Terms of BSIM4 4.5](LICENSES/B4TERMS_OF_USE.4.5) |
| BSIM3 3.3.0 | Copyright 2004 Regents of the University of California. All rights reserved. Min-Chie Jeng, Jianhui Huang, Mansun Chan, Weidong Liu, Xuemei Xi | [Terms of BSIM3](LICENSES/B3TERMS_OF_USE) |
| BSIM3 3.2.4 | Copyright 2001 Regents of the University of California. All rights reserved. The same authors | [Terms of BSIM3](LICENSES/B3TERMS_OF_USE) |

The terms of Berkeley allow use, change and redistribution. They forbid charging for the code of the
University itself, ask that these notices stay with every copy, and exclude all warranties. Who
distributes Ohmic with this crate has to keep this file and the folder `LICENSES`.

Each file that is derived from Berkeley's code names the original file and version in its first
lines. All other files of this crate are under the licence of Ohmic, MIT or Apache-2.0.
