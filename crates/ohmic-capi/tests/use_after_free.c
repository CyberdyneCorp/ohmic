/* Reads numbers after their results were freed, which the header forbids. tests/programs.rs checks that
 * the sanitizer notices, so that it would notice the same mistake inside the library. */
#include <stdio.h>

#include "ohmic.h"

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    const double *values = NULL;
    size_t rows = 0;
    ohmic_circuit_from_text("Load\nV1 a 0 5\nR1 a 0 1k\n.op\n", NULL, &circuit, NULL);
    ohmic_circuit_run(circuit, NULL, NULL, &results);
    const ohmic_table *table = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0);
    if (ohmic_table_real(table, "v(a)", &values, &rows) != OHMIC_OK || values[0] < 4.9) {
        return 0;
    }
    ohmic_results_free(results);
    printf("%f\n", values[0]);
    return 0;
}
