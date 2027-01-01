# The delay of chosen paths in the finished layout. `queries.tcl` has one command for each of them.
read_liberty $::env(LIBRARY)
read_db $::env(LAYOUT)/6_final.odb
read_sdc $::env(LAYOUT)/6_final.sdc
set_propagated_clock [all_clocks]
read_spef $::env(SPEF)
set options "-path_delay max -fields {capacitance slew input_pins} -format full_clock_expanded -digits 6 -no_line_splits"
source $::env(QUERIES)
