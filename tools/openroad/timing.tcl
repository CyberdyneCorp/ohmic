# Timing and power of the finished layout with one Liberty file, with or without wires.
read_liberty $::env(LIBRARY)
read_db $::env(LAYOUT)/6_final.odb
read_sdc $::env(LAYOUT)/6_final.sdc
set_propagated_clock [all_clocks]
if {$::env(SPEF) ne ""} {
    read_spef $::env(SPEF)
    report_parasitic_annotation -report_unannotated
}
set out $::env(OUT)/$::env(NAME)
check_setup -verbose
report_check_types -max_slew -max_capacitance -violators
set all "-fields {capacitance slew input_pins} -format full_clock_expanded -digits 6 -no_line_splits"
foreach kind {max_rise max_fall min_rise min_fall} {
    report_checks -path_delay $kind -group_path_count 1000 -endpoint_path_count 20 \
        -unique_edges_to_endpoint {*}$all > $out.$kind.rpt
}
report_worst_slack -max -digits 6 > $out.slack
report_worst_slack -min -digits 6 >> $out.slack
report_clock_min_period -include_port_paths >> $out.slack
if {$::env(VCD) ne ""} {
    read_vcd -scope [[ord::get_db_block] getName] $::env(VCD)
    report_activity_annotation
}
report_power -digits 6 > $out.power
report_power -digits 6 -instances [get_cells *] >> $out.power
