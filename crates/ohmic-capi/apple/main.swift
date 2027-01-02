// A capacitor charges through a resistor.
import Ohmic

let netlist = """
A capacitor charges through a resistor
V1 in  0   5
R1 in  out 1k
C1 out 0   1u ic=0
.tran 10u 5m uic
"""
var circuit: OpaquePointer?
var results: OpaquePointer?
guard ohmic_circuit_from_text(netlist, nil, &circuit, nil) == OHMIC_OK,
      ohmic_circuit_run(circuit, nil, nil, &results) == OHMIC_OK else {
    fatalError(String(cString: ohmic_error_text()))
}
let table = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0)
var values: UnsafePointer<Double>?
var rows = 0
if ohmic_table_real(table, "v(out)", &values, &rows) == OHMIC_OK {
    // The numbers belong to the results, so an array copies them.
    let output = Array(UnsafeBufferPointer(start: values, count: rows))
    print("ends at \((output[rows - 1] * 1000).rounded() / 1000) V")
}
ohmic_results_free(results)
ohmic_circuit_free(circuit)
