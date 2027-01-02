/* Does a regulator keep its limits, which part matters most, and what if one fails?
 * Run it in the main folder of Ohmic. */
#include <math.h>
#include <stdio.h>

#include "ohmic.h"

/* Prints the error if there is one. */
static int failed(ohmic_status status) {
    if (status != OHMIC_OK) {
        printf("%s: %s\n", ohmic_status_name(status), ohmic_error_text());
    }
    return status != OHMIC_OK;
}

static void print_limits(const ohmic_verification_data *found) {
    for (size_t index = 0; index < found->limit_count; ++index) {
        const ohmic_limit_result *result = found->limits[index];
        const ohmic_limit *limit = result->limit;
        const ohmic_finding *worst = result->worst;
        printf("%s: %s, at worst %.3g %s under condition %zu\n", limit->measurement,
               result->verdict == OHMIC_PASS ? "pass" : "missed", worst->value, limit->unit,
               worst->condition);
    }
}

static void print_parts(const ohmic_ranking_data *found) {
    const ohmic_ranked *level = found->measurements[0];
    const ohmic_effects *effects = level->conditions[0];
    /* The largest come first. */
    for (size_t index = 0; index < 3 && index < effects->effect_count; ++index) {
        const ohmic_effect *effect = effects->effects[index];
        printf("%s moves the %s by %.0f mV\n", effect->part->name, level->measurement,
               1e3 * fabs(effect->up));
    }
    if (level->tighten_first != NULL) {
        printf("tighten %s first\n", level->tighten_first->name);
    }
}

static void print_faults(const ohmic_fault_report_data *found) {
    size_t kept = 0;
    for (size_t index = 0; index < found->fault_count; ++index) {
        kept += found->faults[index]->outcome == OHMIC_FAULT_KEPT;
    }
    printf("%zu of %zu faults do no harm\n", kept, found->fault_count);
    /* The worst comes first. */
    const ohmic_fault *worst = found->faults[0];
    printf("the worst is %s %s", worst->part, worst->fault);
    if (worst->missed_count > 0) {
        printf(", where %s is %.3g %s", worst->missed[0]->limit->measurement,
               worst->missed[0]->finding->value, worst->missed[0]->limit->unit);
    }
    printf("\n");
}

int main(void) {
    const char *path = "examples/what_if/regulator.spec";
    ohmic_specification *specification = NULL;
    ohmic_verification *verification = NULL;
    ohmic_ranking *ranking = NULL;
    ohmic_fault_report *report = NULL;
    int result = 1;

    if (!failed(ohmic_specification_from_file(path, NULL, &specification, NULL)) &&
        !failed(ohmic_specification_verify(specification, NULL, &verification)) &&
        !failed(ohmic_specification_rank(specification, NULL, &ranking)) &&
        !failed(ohmic_specification_faults(specification, NULL, &report))) {
        print_limits(ohmic_verification_data_of(verification));
        print_parts(ohmic_ranking_data_of(ranking));
        print_faults(ohmic_fault_report_data_of(report));
        result = 0;
    }

    ohmic_fault_report_free(report);
    ohmic_ranking_free(ranking);
    ohmic_verification_free(verification);
    ohmic_specification_free(specification);
    return result;
}
