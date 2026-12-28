# Origin and terms of the HICUM model

HICUM Level 2 was developed by **Michael Schroter** and his team at TU Dresden and the University of
California, San Diego. This crate acknowledges that work, as its terms ask.

The equations are in `model/hicum_l2.va`. That file is derived from the public Verilog-A code of
version 2.34, [hicumL2V2p34.va](https://www.iee.et.tu-dresden.de/iee/eb/forsch/Hicum_PD/HicumQ/hicumL2V2p34.va),
of the [HICUM group](https://www.iee.et.tu-dresden.de/iee/eb/hic_new/hic_intro.html). **It was
changed**, and its first lines say how. The step from 2.34 to 2.4.0 follows the published release
notes and manual of version 2.4.0; the authors' own file of that version was not used. No code of
ngspice or any other simulator is in it. The authors have not checked the result, and errors in it
are not theirs.

With the physical constants of the authors, the model gives the results that they published for
version 2.4.0 in all digits that a solver finds: see `crates/ohmic-session/tests/hicum.rs`.

The notice and terms of the original:

> COPYRIGHT NOTICE (Originator: Michael Schroter)
>
> The terms under which the HICUM/L2 software is provided are as follows:
> The Software is distributed as is, completely without expressed
> or implied warranty or service support. Michael Schroter and his team
> members are not liable for the condition or performance of the software.
> Michael Schroter owns the copyright and grants users a perpetual,
> irrevocable, worldwide, non-exclusive, royalty-free license with respect
> to the software as set forth below.
> Michael Schroter hereby disclaims all implied warranties.
> Michael Schroter grants the users the right to modify, copy, and
> redistribute the software and documentation, both within the user's
> organization and externally, subject to the following restrictions.
> 1. The users agree not to charge for the model owner code itself but may
> charge for additions, extensions, or support.
> 2. In any product based on the software, the users agree to acknowledge
> Michael Schroter that developed the model and software. This
> acknowledgment shall appear in the product documentation.
> 3. Users agree to obey all government restrictions governing
> redistribution or export of the software.
> 4. The Users agree to reproduce any copyright notice which appears on
> the software and documentation on any copy or modification of such
> made available to others.

Who distributes Ohmic with this crate has to keep this file and the notice in the model file. All
other files of this crate are under the licence of Ohmic, MIT or Apache-2.0.
