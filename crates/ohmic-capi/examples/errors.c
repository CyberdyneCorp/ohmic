/* Mistakes in a netlist, in a call and in a circuit. None of them ends the program. */
#include <stdio.h>

#include "ohmic.h"

static const char MISTAKE[] =
    "A netlist with a mistake\n"
    "V1 in  0   5\n"
    "R1 in  out 1k5\n"
    "R2 out 0   1k\n"
    ".op\n";

static const char CONFLICT[] =
    "Two sources disagree about one node\n"
    "V1 a 0 1\n"
    "V2 a 0 2\n"
    "R1 a 0 1k\n"
    ".op\n";

static void mistake_in_the_netlist(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_messages *messages = NULL;
    ohmic_load_options options = {0};
    options.size = sizeof options;
    options.path = "mistake.cir";

    ohmic_status status = ohmic_circuit_from_text(MISTAKE, &options, &circuit, &messages);
    printf("%s, circuit is %s\n", ohmic_status_name(status), circuit == NULL ? "null" : "there");
    for (size_t index = 0; index < ohmic_messages_count(messages); ++index) {
        if (ohmic_messages_severity(messages, index) == OHMIC_ERROR) {
            printf("line %zu, column %zu: %s\n", ohmic_messages_line(messages, index),
                   ohmic_messages_column(messages, index), ohmic_messages_text(messages, index));
            printf("help: %s\n", ohmic_messages_help(messages, index));
        }
    }
    ohmic_messages_free(messages);
}

static void mistakes_in_calls(void) {
    ohmic_results *results = NULL;
    printf("%s: ", ohmic_status_name(ohmic_circuit_run(NULL, NULL, NULL, &results)));
    printf("%s\n", ohmic_error_text());

    ohmic_circuit *circuit = NULL;
    ohmic_circuit_from_text(CONFLICT, NULL, &circuit, NULL);
    ohmic_circuit_free(circuit);
    printf("%s: ", ohmic_status_name(ohmic_circuit_run(circuit, NULL, NULL, &results)));
    printf("%s\n", ohmic_error_text());
}

static void circuit_without_an_answer(void) {
    ohmic_circuit *circuit = NULL;
    ohmic_results *results = NULL;
    ohmic_circuit_from_text(CONFLICT, NULL, &circuit, NULL);
    ohmic_status status = ohmic_circuit_run(circuit, NULL, NULL, &results);
    printf("%s: %s\n", ohmic_status_name(status), ohmic_error_text());

    /* The results are there all the same, with what worked. */
    const ohmic_analysis *op = ohmic_results_analysis(results, 0, 0);
    printf("%s: %s\n", ohmic_analysis_name(op), ohmic_analysis_error(op));
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

int main(void) {
    mistake_in_the_netlist();
    mistakes_in_calls();
    circuit_without_an_answer();
    return 0;
}
