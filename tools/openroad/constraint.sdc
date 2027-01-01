# `compare_openroad.py` puts the name of the design and its clock period in ns before these lines.
current_design $design
create_clock -name clk -period $period [get_ports clk]
set_input_transition 0.05 [all_inputs]
set_input_delay 0.4 -clock clk [all_inputs -no_clocks]
set_output_delay 0.4 -clock clk [all_outputs]
set_load 0.01 [all_outputs]
