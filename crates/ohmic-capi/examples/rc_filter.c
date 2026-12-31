/* A capacitor charges through a resistor. The answer is known: v = 5 V * (1 - exp(-t / RC)). */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#include "ohmic.h"

static const char NETLIST[] =
    "A capacitor charges through a resistor\n"
    ".param r=1k\n"
    "V1 in  0   5\n"
    "R1 in  out {r}\n"
    "C1 out 0   1u ic=0\n"
    ".tran 10u 5m uic\n"
    ".meas tran half when v(out)=2.5\n"
    ".end\n";

/* Ends the program with the last error if a call failed. */
static void check(ohmic_status status) {
    if (status != OHMIC_OK) {
        fprintf(stderr, "%s: %s\n", ohmic_status_name(status), ohmic_error_text());
        exit(1);
    }
}

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    check(ohmic_circuit_from_text(NETLIST, NULL, &circuit, NULL));
    check(ohmic_circuit_run(circuit, NULL, NULL, &results));

    /* The arrays belong to the results. Nothing is copied. */
    const ohmic_analysis *tran = ohmic_results_analysis_named(results, 0, "tran");
    const ohmic_table *table = ohmic_analysis_table(tran, 0);
    const double *time = NULL;
    const double *output = NULL;
    size_t rows = 0;
    check(ohmic_table_scale(table, &time, &rows));
    check(ohmic_table_real(table, "v(out)", &output, &rows));

    double largest = 0;
    for (size_t row = 0; row < rows; ++row) {
        double exact = 5 * (1 - exp(-time[row] / 1e-3));
        largest = fmax(largest, fabs(output[row] - exact));
    }
    double half = 0;
    check(ohmic_analysis_measurement_named(tran, "half", &half));
    printf("%s\n", ohmic_circuit_title(circuit));
    printf("ends at %.3f %s\n", output[rows - 1], ohmic_table_unit(table, "v(out)"));
    printf("half after %.0f us\n", half * 1e6);
    printf("off by less than 1 mV: %s\n", largest < 1e-3 ? "yes" : "no");

    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
    return 0;
}
