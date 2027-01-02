/* A small program for the simulator of iOS, and for every other system: a transient analysis of an RC
 * circuit, and a circuit with a model in Verilog-A. Its argument is the folder of square.va.
 *
 * It works on a thread with 512 KiB of stack, which is what threads other than the first one have on iOS.
 * The first line says that the program was started at all, and the last one that everything was right. */
#include <math.h>
#include <pthread.h>
#include <stdio.h>

#include "ohmic.h"

static const char RC[] =
    "A capacitor charges through a resistor\n"
    "V1 in  0   5\n"
    "R1 in  out 1k\n"
    "C1 out 0   1u ic=0\n"
    ".tran 10u 5m uic\n";

/* v + v * v = 1, as 1 kOhm is in series with 1 mA/V^2. */
static const char SQUARE[] =
    "A model in Verilog-A\n"
    ".hdl \"square.va\"\n"
    ".model m square_law k=1m\n"
    "V1 in  0   1\n"
    "R1 in  out 1k\n"
    "N1 out 0   m\n"
    ".op\n";

struct task {
    /* A file in the folder of square.va. It needs not exist. */
    char path[1024];
    int failures;
};

static void expect(struct task *task, int is_right, const char *what) {
    printf("%s: %s\n", what, is_right ? "right" : "WRONG");
    task->failures += !is_right;
}

/* Runs a netlist, and gives the first table. The results are freed by the caller. */
static ohmic_results *run(const struct task *task, const char *netlist,
                          const ohmic_table **table) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    ohmic_load_options options = {0};
    options.size = sizeof options;
    options.path = task->path;
    if (ohmic_circuit_from_text(netlist, &options, &circuit, NULL) != OHMIC_OK ||
        ohmic_circuit_run(circuit, NULL, NULL, &results) != OHMIC_OK) {
        printf("%s: %s\n", ohmic_status_name(ohmic_error_status()), ohmic_error_text());
    }
    ohmic_circuit_free(circuit);
    *table = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0);
    return results;
}

static void *work(void *argument) {
    struct task *task = argument;
    const ohmic_table *table = NULL;
    const double *time = NULL;
    const double *output = NULL;
    size_t rows = 0;

    ohmic_results *results = run(task, RC, &table);
    int is_right = ohmic_table_scale(table, &time, &rows) == OHMIC_OK &&
                   ohmic_table_real(table, "v(out)", &output, &rows) == OHMIC_OK && rows > 100;
    for (size_t row = 0; row < rows && is_right; ++row) {
        is_right = fabs(output[row] - 5 * (1 - exp(-time[row] / 1e-3))) < 1e-3;
    }
    expect(task, is_right, "transient of an RC circuit");
    ohmic_results_free(results);

    results = run(task, SQUARE, &table);
    is_right = ohmic_table_real(table, "v(out)", &output, &rows) == OHMIC_OK && rows == 1 &&
               fabs(output[0] - (sqrt(5) - 1) / 2) < 1e-6;
    expect(task, is_right, "a model in Verilog-A");
    ohmic_results_free(results);
    return NULL;
}

int main(int count, char **arguments) {
    printf("ohmic %s begins\n", ohmic_version());
    fflush(stdout);
    struct task task = {{0}, 0};
    int length = snprintf(task.path, sizeof task.path, "%s/program.cir",
                          count > 1 ? arguments[1] : ".");
    if (length < 0 || (size_t)length >= sizeof task.path) {
        printf("the path is too long\n");
        return 1;
    }

    ohmic_limit_threads(2);
    pthread_attr_t small;
    pthread_t thread;
    if (pthread_attr_init(&small) != 0 || pthread_attr_setstacksize(&small, 512 * 1024) != 0 ||
        pthread_create(&thread, &small, work, &task) != 0) {
        printf("no thread\n");
        return 1;
    }
    pthread_join(thread, NULL);
    pthread_attr_destroy(&small);
    printf("%s\n", task.failures == 0 ? "all good" : "not good");
    return task.failures == 0 ? 0 : 1;
}
