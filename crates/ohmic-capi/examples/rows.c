/* Follows an oscillation while it is computed, and ends the run once it has died away. */
#include <math.h>
#include <stdio.h>
#include <string.h>

#include "ohmic.h"

/* It would run for 10 s, with a row at least every 10 us. */
static const char TANK[] =
    "A tank circuit\n"
    "L1 a 0 1m ic=0\n"
    "C1 a 0 1u ic=1\n"
    "R1 a 0 1k\n"
    ".tran 10u 10 uic\n";

struct follower {
    size_t column;
    size_t rows;
    double last_time;
    double last_large;
};

/* Ohmic calls this in the thread that called ohmic_circuit_run_rows. */
static int32_t follow(const ohmic_rows *rows, void *user) {
    struct follower *self = user;
    if (rows->event == OHMIC_ROWS_BEGIN) {
        for (size_t signal = 0; signal < rows->signal_count; ++signal) {
            if (strcmp(rows->signals[signal], "v(a)") == 0) {
                self->column = signal;
            }
        }
    }
    for (size_t row = 0; row < rows->count; ++row) {
        const double *values = rows->values + row * rows->signal_count;
        self->last_time = values[0];
        if (fabs(values[self->column]) > 0.01) {
            self->last_large = values[0];
        }
    }
    self->rows += rows->count;
    /* Any answer but 0 ends the run. */
    return self->last_time > self->last_large + 2e-3;
}

int main(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    struct follower self = {0};
    ohmic_rows_options rows = {0};
    rows.size = sizeof rows;
    rows.function = follow;
    rows.user = &self;
    rows.block_rows = 100;

    ohmic_circuit_from_text(TANK, NULL, &circuit, NULL);
    ohmic_status status = ohmic_circuit_run_rows(circuit, NULL, NULL, &rows, &results);
    printf("%s\n", ohmic_status_name(status));
    printf("below 10 mV after about %.0f ms\n", 1e3 * self.last_large);

    /* The rows until then are there, as after any other run. */
    const double *time = NULL;
    size_t count = 0;
    const ohmic_table *table = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0);
    if (ohmic_table_scale(table, &time, &count) == OHMIC_OK) {
        printf("all rows are in the results: %s\n", count >= self.rows ? "yes" : "no");
        printf("the run was ended early: %s\n", time[count - 1] < 1 ? "yes" : "no");
    }
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
    return status == OHMIC_STOPPED ? 0 : 1;
}
