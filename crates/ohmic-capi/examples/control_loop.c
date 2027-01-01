/* A circuit beside a control loop: the program looks at a capacitor once in a millisecond, and turns its
 * pin on below 2.5 V. */
#include <stdio.h>
#include <stdlib.h>

#include "ohmic.h"

static const char NETLIST[] =
    "A program charges a capacitor\n"
    "Vpin pin 0   external rser=30\n"
    "R1   pin out 10k\n"
    "C1   out 0   1u\n"
    "R2   out 0   100k\n"
    ".end\n";

/* How long the pin takes to change its level. */
static const double EDGE = 1e-6;

static void check(ohmic_status status) {
    if (status != OHMIC_OK) {
        fprintf(stderr, "%s: %s\n", ohmic_status_name(status), ohmic_error_text());
        exit(1);
    }
}

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_live *live = NULL;
    check(ohmic_circuit_from_text(NETLIST, NULL, &circuit, NULL));
    /* An hour surely suffices. */
    check(ohmic_circuit_live(circuit, ".tran 100u 3600", NULL, &live, NULL));

    double level = 0;
    double output = 0;
    double lowest = 5;
    double highest = 0;
    for (int millisecond = 1; millisecond <= 200; ++millisecond) {
        double now = 0;
        check(ohmic_live_time(live, &now));
        check(ohmic_live_value(live, "v(out)", &output));
        double wanted = output < 2.5 ? 5 : 0;
        if (wanted != level) {
            ohmic_point edge[] = {{now, level}, {now + EDGE, wanted}};
            check(ohmic_live_drive(live, "vpin", edge, 2));
            level = wanted;
        }

        ohmic_results *slice = NULL;
        check(ohmic_live_go_on(live, millisecond * 1e-3, NULL, &slice));
        const ohmic_table *table = ohmic_analysis_table(ohmic_results_analysis(slice, 0, 0), 0);
        const double *values = NULL;
        size_t rows = 0;
        check(ohmic_table_real(table, "v(out)", &values, &rows));
        for (size_t row = 0; row < rows && millisecond > 20; ++row) {
            lowest = values[row] < lowest ? values[row] : lowest;
            highest = values[row] > highest ? values[row] : highest;
        }
        ohmic_results_free(slice);
    }
    printf("between %.2f V and %.2f V\n", lowest, highest);

    ohmic_live_free(live);
    ohmic_circuit_free(circuit);
    return 0;
}
