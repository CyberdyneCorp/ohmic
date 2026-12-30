# Extracts the wires of the finished layout and writes them with the totals of each net, in fF and ohm.
read_liberty $::env(LIBRARY)
read_db $::env(LAYOUT)/6_final.odb
set_extraction_rules_file $::env(RULES)
define_process_corner -ext_model_index 0 X
extract_parasitics {*}$::env(EXTRACT_OPTIONS)
write_spef {*}$::env(SPEF_OPTIONS) $::env(OUT)/$::env(NAME).spef
set file [open $::env(OUT)/$::env(NAME).nets w]
foreach net [[ord::get_db_block] getNets] {
    if {[$net getSigType] in {POWER GROUND}} continue
    puts $file "[$net getName] [$net getTotalCapacitance] [$net getTotalCouplingCap] [$net getTotalResistance]"
}
close $file
