/* Compares a layout with two schematics. Run it in the main folder of Ohmic. */
#include <stdio.h>

#include "ohmic.h"

static void print_messages(const ohmic_messages *messages) {
    for (size_t index = 0; index < ohmic_messages_count(messages); ++index) {
        printf("  %s\n", ohmic_messages_full(messages, index));
    }
}

static void print_differences(const ohmic_comparison_data *found) {
    printf("  nets: %zu in the layout, %zu in the schematic\n", found->nets[0], found->nets[1]);
    for (size_t index = 0; index < found->class_count; ++index) {
        const ohmic_device_class *one = found->classes[index];
        printf("  %s: %zu and %zu\n", one->name, one->devices[0], one->devices[1]);
    }
    for (size_t index = 0; index < found->size_count; ++index) {
        const ohmic_size_difference *one = found->sizes[index];
        printf("  %s of %s is %g, and of %s %g\n", one->size, one->devices[0], one->numbers[0],
               one->devices[1], one->numbers[1]);
    }
    for (size_t index = 0; index < found->lonely_in_schematic_count; ++index) {
        printf("  only in the schematic: %s\n", found->lonely_in_schematic[index]->name);
    }
    for (size_t index = 0; index < found->lonely_in_layout_count; ++index) {
        printf("  only in the layout: %s\n", found->lonely_in_layout[index]->name);
    }
}

static int compare(const char *layout_path, const char *schematic_path) {
    ohmic_input layout = {0};
    layout.size = sizeof layout;
    layout.path = layout_path;
    ohmic_input schematic = {0};
    schematic.size = sizeof schematic;
    schematic.path = schematic_path;
    ohmic_layout_options options = {0};
    options.size = sizeof options;
    options.process = "sky130";

    ohmic_comparison *comparison = NULL;
    ohmic_messages *messages = NULL;
    ohmic_status status = ohmic_compare(&layout, &schematic, &options, &comparison, &messages);
    printf("%s: ", schematic_path);
    if (status == OHMIC_OK) {
        const ohmic_comparison_data *found = ohmic_comparison_data_of(comparison);
        printf("%s\n", found->verdict == OHMIC_MATCH ? "match" : "mismatch");
        print_differences(found);
    } else {
        printf("%s\n", ohmic_error_text());
    }
    /* Also warnings about a comparison that worked. */
    print_messages(messages);
    ohmic_messages_free(messages);
    ohmic_comparison_free(comparison);
    return status == OHMIC_OK;
}

int main(void) {
    const char *layout = "examples/lvs/inverter.gds";
    int good = compare(layout, "examples/lvs/inverter.spice");
    good &= compare(layout, "examples/lvs/inverter_open.spice");
    return good ? 0 : 1;
}
