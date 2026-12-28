# Origin and terms of the BSIM models

The models BSIM1 to BSIM4 and BSIMSOI were developed by the **BSIM Research Group of the University of
California, Berkeley**. This crate acknowledges that work, as its terms ask.

The equations in this crate are derived from Berkeley's C code, in the copy that ngspice 47
distributes. **They were changed**: rewritten in Rust, divided into functions, with derivatives by
dual numbers in place of the written ones, and with several versions in one place. Berkeley and the
ngspice team have not checked the result, and errors in it are not theirs. No other code of ngspice
is used.

| Version | Copyright notice of the original | Terms |
| --- | --- | --- |
| BSIM1 | Copyright 1990 Regents of the University of California. All rights reserved. Author: 1985 Hong J. Park, Thomas L. Quarles | [Terms of SPICE3](LICENSES/BSD-3-Clause.txt) |
| BSIM2 | Copyright 1990 Regents of the University of California. All rights reserved. Author: 1985 Hong J. Park, Thomas L. Quarles; 1988 Min-Chie Jeng, Hong J. Park, Thomas L. Quarles | [Terms of SPICE3](LICENSES/BSD-3-Clause.txt) |
| BSIM4 4.8.3 | Copyright (c) 2025 University of California. Project Directors: Prof. Sayeef Salahuddin and Prof. Chenming Hu. [Developers](https://www.bsim.berkeley.edu/models/bsim4/auth_bsim4/) | [Educational Community License 2.0](LICENSES/ECL-2.0.txt) |
| BSIM4 4.7.0 and 4.6.5 | Copyright 2006 Regents of the University of California. All rights reserved. Weidong Liu, Xuemei Xi, Mohan Dunga, Wenwei Yang, Tanvir Morshed, Darsen Lu, Ali Niknejad, Chenming Hu | [Terms of BSIM4](LICENSES/B4TERMS_OF_USE) |
| BSIM4 4.5.0 | Copyright 2005 Regents of the University of California. All rights reserved. Weidong Liu, Xuemei Xi, Mohan Dunga, Ali Niknejad, Chenming Hu | [Terms of BSIM4 4.5](LICENSES/B4TERMS_OF_USE.4.5) |
| BSIM3 3.3.0 | Copyright 2004 Regents of the University of California. All rights reserved. Min-Chie Jeng, Jianhui Huang, Mansun Chan, Gary W. Ng, Weidong Liu, Xuemei Xi | [Terms of BSIM3](LICENSES/B3TERMS_OF_USE) |
| BSIM3 3.2.4 | Copyright 2001 Regents of the University of California. All rights reserved. The same authors | [Terms of BSIM3](LICENSES/B3TERMS_OF_USE) |
| BSIM3 3.1 | Copyright 1990 Regents of the University of California. All rights reserved. Author: 1995 Min-Chie Jeng and Mansun Chan. Modified by Mansun Chan (1995) and Paolo Nenzi 2002; BSIM3v3.1, released by yuhua 96/12/08 | [Terms of SPICE3](LICENSES/BSD-3-Clause.txt) |
| BSIM3 3.0 | Copyright 1990 Regents of the University of California. All rights reserved. Author: 1991 JianHui Huang and Min-Chie Jeng; 1995 Min-Chie Jeng and Mansun Chan. Modified by Mansun Chan (1995) | [Terms of SPICE3](LICENSES/BSD-3-Clause.txt) |
| BSIMSOI 4.4 | Copyright 2010 Regents of the University of California. All rights reserved. Samuel Fung, Dennis Sinitsky, Stephen Tang, Pin Su, Hui Wan, Wei Jin, Xuemei Xi, Wenwei Yang, Chung-Hsun Lin, Ali Niknejad, Chenming Hu; released by Tanvir Morshed on 12/16/2010 | [Terms of BSIMSOI](LICENSES/BSIMSOI_TERMS_OF_USE) |
| BSIM3SOI PD 2.2.3 | Copyright 1990 Regents of the University of California. All rights reserved. Author: 1998 Samuel Fung, Dennis Sinitsky and Stephen Tang. Modified by Pin Su, Weidong Liu, Jan Feng, Wei Jin and Hui Wan | [Terms of BSIMSOI](LICENSES/BSIMSOI_TERMS_OF_USE) |
| BSIMDD 2.1 and BSIMFD 2.1 | Copyright 1999 Regents of the University of California. All rights reserved. Author: Weidong Liu and Pin Su Feb 1999; 1998 Samuel Fung, Dennis Sinitsky and Stephen Tang. Modified by Pin Su and Wei Jin 99/9/27 | [Terms of BSIMSOI](LICENSES/BSIMSOI_TERMS_OF_USE) |

BSIM1 and BSIM2 are part of SPICE3, and the files of BSIM3 3.0 and 3.1 come without terms of their own.
The terms of the whole program hold for them, as the file `COPYING` of ngspice has them.

The files of BSIMSOI 4.4 name Darsen Lu, Tanvir Morshed, Larry Wagner, Calvin Bittner and Geoffrey Coram as authors of
later changes as well.

Weidong Liu and Xuemei Xi also changed the files of others, and Chenming Hu directed the BSIM4 project. The
copies of ngspice name Paolo Nenzi, Dietmar Warning and Holger Vogt as authors of later changes to some of them.

The files of BSIM4 4.8.3 carry this notice:

> Licensed under Educational Community License, Version 2.0 (the "License"); you may not use this file except in
> compliance with the License. You may obtain a copy of the license at <http://opensource.org/licenses/ECL-2.0>
> Unless required by applicable law or agreed to in writing, software distributed under the License is distributed on
> an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied. See the License for the
> specific language governing permissions and limitations under the License.
>
> BSIM4 model is supported by the members of Silicon Integration Initiative's Compact Model Coalition. A link to the
> most recent version of this standard can be found at: <http://www.si2.org/cmc>

That statement is about the original. The Compact Model Coalition has no part in this crate.

The terms of Berkeley allow use, change and redistribution. They forbid charging for the code of the
University itself, ask that these notices stay with every copy, and exclude all warranties. Who
distributes Ohmic with this crate has to keep this file and the folder `LICENSES`.

Each file that is derived from Berkeley's code names the original file and version in its first
lines. All other files of this crate are under the licence of Ohmic, MIT or Apache-2.0.
