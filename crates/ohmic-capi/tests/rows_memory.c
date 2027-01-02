/*
 * Runs a transient analysis of some seconds and writes its rows to a file. Prints the number of rows and the
 * most memory that the program had, in KiB. A limit for the size of files, in bytes, stands for a full disk.
 *
 *     rows_memory SECONDS FILE keep|discard [LIMIT]
 */
#define _XOPEN_SOURCE 700
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>

#include "ohmic.h"

static int32_t count(const ohmic_rows *rows, void *user) {
    *(size_t *)user += rows->count;
    return 0;
}

static void limit_files(const char *bytes) {
    struct rlimit limit;
    limit.rlim_cur = limit.rlim_max = (rlim_t)strtoul(bytes, NULL, 10);
    /* Writing more is an error then, instead of the end of the program. */
    signal(SIGXFSZ, SIG_IGN);
    setrlimit(RLIMIT_FSIZE, &limit);
}

int main(int argument_count, char **arguments) {
    if (argument_count < 4) {
        return 2;
    }
    char netlist[200];
    snprintf(netlist, sizeof netlist,
             "Long\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1n\n.tran 1u %s 0 1u\n", arguments[1]);
    if (argument_count > 4) {
        limit_files(arguments[4]);
    }
    size_t rows = 0;
    ohmic_rows_options options = {0};
    options.size = sizeof options;
    options.function = count;
    options.user = &rows;
    options.raw_path = arguments[2];
    options.discard = strcmp(arguments[3], "discard") == 0;

    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    ohmic_circuit_from_text(netlist, NULL, &circuit, NULL);
    ohmic_status status = ohmic_circuit_run_rows(circuit, NULL, NULL, &options, &results);
    if (status != OHMIC_OK) {
        printf("%s: %s\n", ohmic_status_name(status), ohmic_error_text());
        printf("results are %s\n", results == NULL ? "null" : "there");
        return 0;
    }
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);

    struct rusage used;
    getrusage(RUSAGE_SELF, &used);
    printf("%zu %ld\n", rows, used.ru_maxrss);
    return 0;
}
