/*
 * Ohmic, a circuit simulator that reads SPICE netlists: the interface for C.
 *
 * The guide has complete programs: https://cyberdynecorp.github.io/ohmic/docs/library/c/
 * For C++20, ohmic.hpp makes classes of this file.
 *
 *     ohmic_circuit *circuit = NULL;
 *     ohmic_results *results = NULL;
 *     if (ohmic_circuit_from_text(netlist, NULL, &circuit, NULL) != OHMIC_OK ||
 *         ohmic_circuit_run(circuit, ".tran 10u 5m", NULL, &results) != OHMIC_OK) {
 *         fprintf(stderr, "%s\n", ohmic_error_text());
 *     }
 *
 * RULES
 *
 * Handles. ohmic_circuit * and the other pointers to incomplete types are handles, not addresses.
 * Never read what they point to. A handle that is null, was freed, or is of another kind gives
 * OHMIC_ARGUMENT, and no harm is done.
 *
 * Who frees. You free what a function gives you through a pointer to a pointer, with the function
 * ohmic_..._free of its kind. Analyses, tables, and what ohmic_results_messages returns are parts of
 * results: they are not freed and end with the results. Freeing null does nothing.
 *
 * Texts are UTF-8 and end with a zero byte. Those that you pass are copied. Those that you get
 * belong to the object that you asked, and are valid until it is freed. The same is true for arrays
 * of numbers. Do not change or free them.
 *
 * Errors. A function that returns ohmic_status has done its work if that is OHMIC_OK. After an error,
 * handles that it would give are null, but see ohmic_circuit_run. A function that returns something
 * else gives NULL or 0 after an error. In both cases ohmic_error_text() says what is wrong.
 *
 * Numbers of points, analyses, tables and so on count from 0.
 *
 * Names of signals, sources and parameters are written as in a netlist. Upper and lower case are the same.
 *
 * Threads. Every function can be called from every thread. Several threads can use the same circuit
 * and the same results at once. A live analysis belongs to one thread at a time: a second one gets
 * OHMIC_BUSY. An object can be freed while a call in another thread uses it, but the texts and
 * numbers that you got from it are gone.
 *
 * Files. A netlist can read every file that your program may read, with .include, .lib, .hdl and
 * others. This is the default of all interfaces of Ohmic, and there is no setting for it here. A
 * netlist cannot write files or start programs, and scripts between .control and .endc are not run. A
 * netlist has at most 5,000,000 statements, 5,000,000 elements, 2,000,000 instances of subcircuits
 * and 100,000 includes, a file at most 256 MiB, and a sweep at most 1,000,000 points. The time and
 * the memory of a simulation have no limit. So do not load netlists of strangers in this way.
 *
 * WHAT CANNOT BE CHECKED
 *
 * These mistakes are undefined behaviour, as with every library in C:
 * - a text without a zero byte at its end, or an array that is shorter than its count says
 * - a pointer to a place that does not exist, or is too small for the result
 * - changing a text, an array or a struct in another thread while a call reads it
 * - using a text or an array of Ohmic after its object was freed
 * - a progress function that does not return in the ordinary way, but with longjmp or an exception
 *
 * If the memory runs out, the program ends.
 */
#ifndef OHMIC_H
#define OHMIC_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The version of this file. ohmic_version() has that of the library. */
#define OHMIC_VERSION "0.4.0"

/*
 * Compare it with ohmic_abi_version(). If they differ, compile the program again with the header that
 * belongs to the library.
 */
#define OHMIC_ABI_VERSION 1

/* What a function answers. Later versions may have more values. */
typedef int32_t ohmic_status;
enum {
    OHMIC_OK = 0,
    /* A call makes no sense, as with a null pointer or a parameter that does not exist. */
    OHMIC_ARGUMENT = 1,
    /* The text of the netlist or of an analysis has errors. */
    OHMIC_NETLIST = 2,
    /* An analysis has no result, for example because it does not converge. */
    OHMIC_SIMULATION = 3,
    /* There is no such signal, analysis, table or measurement, or it has no value. */
    OHMIC_NOT_FOUND = 4,
    /* The file cannot be read. */
    OHMIC_FILE = 5,
    /* A stop handle or a progress function ended the work. */
    OHMIC_STOPPED = 6,
    /* Another thread is using the live analysis. */
    OHMIC_BUSY = 7,
    /* Ohmic itself has a mistake. Please report it. */
    OHMIC_INTERNAL = 8
};

/* A netlist that was read. It never changes. */
typedef struct ohmic_circuit ohmic_circuit;
/* A list of errors and warnings. */
typedef struct ohmic_messages ohmic_messages;
/* What analyses gave, at one point or at many. */
typedef struct ohmic_results ohmic_results;
/* One analysis at one point. A part of results. */
typedef struct ohmic_analysis ohmic_analysis;
/* Signals over the same scale. A part of results. */
typedef struct ohmic_table ohmic_table;
/* A transient analysis that waits for the program. */
typedef struct ohmic_live ohmic_live;
/* Ends a calculation from another thread. */
typedef struct ohmic_stop ohmic_stop;

/* ---- Versions, errors and numbers ---------------------------------------------------------- */

/* The number to compare with OHMIC_ABI_VERSION. */
uint32_t ohmic_abi_version(void);

/* The version of the library, such as "0.4.0". */
const char *ohmic_version(void);

/*
 * A sentence about the last error in this thread, or an empty text. A call that works does not change
 * it. It is valid until the next error in this thread. For mistakes in a netlist it has a line for each.
 */
const char *ohmic_error_text(void);

/* The status of the last error in this thread, for functions that do not return one. */
ohmic_status ohmic_error_status(void);

/*
 * Forgets the last error in this thread. Functions such as ohmic_table_row_count give 0 after an error,
 * but also when 0 is the answer. Clear the error before the call to tell the two apart after it.
 */
void ohmic_error_clear(void);

/* A word for a status, such as "netlist". */
const char *ohmic_status_name(ohmic_status status);

/* Reads a number with a SPICE suffix: "4.7k" is 4700, and "2meg" is two million. */
ohmic_status ohmic_parse_number(const char *text, double *value);

/* ---- Stopping from another thread ----------------------------------------------------------- */

/* Makes a stop handle. Give it to calls that may take long. */
ohmic_status ohmic_stop_new(ohmic_stop **stop);

/*
 * Asks every call with this handle to end. They do so soon, with OHMIC_STOPPED. The handle stays
 * stopped: take a new one for the next work. This can be called from any thread, but not from a signal
 * handler.
 */
ohmic_status ohmic_stop_request(const ohmic_stop *stop);

/* Calls that use the handle go on, and nothing can stop them any more. */
void ohmic_stop_free(ohmic_stop *stop);

/* ---- Messages ------------------------------------------------------------------------------- */

/* What ohmic_messages_severity returns. */
enum { OHMIC_WARNING = 1, OHMIC_ERROR = 2 };

/* What ohmic_messages_about returns. Later versions may have more values. */
enum {
    /* The text of a netlist, at a place. */
    OHMIC_ABOUT_NETLIST = 1,
    /* A result that is there all the same. */
    OHMIC_ABOUT_RESULT = 2,
    /* A test in the circuit that has failed, such as an assertion in SystemVerilog. */
    OHMIC_ABOUT_TEST = 3
};

void ohmic_messages_free(ohmic_messages *messages);
size_t ohmic_messages_count(const ohmic_messages *messages);
int32_t ohmic_messages_severity(const ohmic_messages *messages, size_t index);
int32_t ohmic_messages_about(const ohmic_messages *messages, size_t index);
/* Stays the same between versions, such as "E0202". Empty for messages about results. */
const char *ohmic_messages_code(const ohmic_messages *messages, size_t index);
/* The sentence, without code and place. */
const char *ohmic_messages_text(const ohmic_messages *messages, size_t index);
/* The file, or the name that you gave the text. Empty if there is no place. */
const char *ohmic_messages_path(const ohmic_messages *messages, size_t index);
/* Line and column count from 1. They are 0 if there is no place. */
size_t ohmic_messages_line(const ohmic_messages *messages, size_t index);
size_t ohmic_messages_column(const ohmic_messages *messages, size_t index);
/* How to correct it, or an empty text. */
const char *ohmic_messages_help(const ohmic_messages *messages, size_t index);
/* All of this in one line, as compilers write it: "a.cir:3:12: error[E0202]: ..." */
const char *ohmic_messages_full(const ohmic_messages *messages, size_t index);

/* ---- Circuits ------------------------------------------------------------------------------- */

/*
 * A name with a number. In a circuit that is loaded, "r" is a .param, and "r2[r]" or "x1.m1[w]" is a
 * value of one device.
 */
typedef struct ohmic_value {
    const char *name;
    double value;
} ohmic_value;

/*
 * How a netlist is read. Set size to sizeof(ohmic_load_options) and all that you do not need to 0:
 *
 *     ohmic_load_options options = {0};
 *     options.size = sizeof options;
 */
typedef struct ohmic_load_options {
    size_t size;
    /* Only for a text: its name in messages, in whose folder included files are looked for. A name that
     * ends with .kicad_sch says that the text is a schematic of KiCad. */
    const char *path;
    /* "ngspice", "hspice", "pspice" or "ltspice". Null leaves it to the netlist. */
    const char *dialect;
    /* Values in place of those of .param statements. "temper" is the temperature in degrees Celsius. */
    const ohmic_value *parameters;
    size_t parameter_count;
    /* May be null. */
    const ohmic_stop *stop;
} ohmic_load_options;

/*
 * Reads a netlist from a text, whose first line is the title. options may be null.
 *
 * messages may be null. Otherwise it gets a list of all errors and warnings, also after an error, unless
 * the call failed before the text was read. Free it with ohmic_messages_free.
 */
ohmic_status ohmic_circuit_from_text(const char *text, const ohmic_load_options *options,
                                     ohmic_circuit **circuit, ohmic_messages **messages);

/* The same for a file: a netlist, or a schematic of KiCad (.kicad_sch) with its sheets. */
ohmic_status ohmic_circuit_from_file(const char *path, const ohmic_load_options *options,
                                     ohmic_circuit **circuit, ohmic_messages **messages);

/* Results of the circuit stay valid. */
void ohmic_circuit_free(ohmic_circuit *circuit);

/* The first line of the netlist. */
const char *ohmic_circuit_title(const ohmic_circuit *circuit);
/* The program whose language the netlist is read in, such as "ngspice". */
const char *ohmic_circuit_dialect(const ohmic_circuit *circuit);
/* The analyses that the netlist asks for, such as "tran". */
size_t ohmic_circuit_analysis_count(const ohmic_circuit *circuit);
const char *ohmic_circuit_analysis_name(const ohmic_circuit *circuit, size_t index);
/* The values of all .param statements and "temper", in the order of their names. */
size_t ohmic_circuit_parameter_count(const ohmic_circuit *circuit);
ohmic_status ohmic_circuit_parameter(const ohmic_circuit *circuit, size_t index, const char **name,
                                     double *value);

/*
 * Gives this circuit with other values. Everything that is computed from a .param follows, and nothing
 * that is computed from a value of a device. The latter is faster, as nothing is compiled again.
 * messages is as for ohmic_circuit_from_text.
 */
ohmic_status ohmic_circuit_with_values(const ohmic_circuit *circuit, const ohmic_value *values,
                                       size_t count, ohmic_circuit **changed,
                                       ohmic_messages **messages);

/*
 * Gives this circuit with other analyses, such as ".tran 1u 1m", with one statement on each line. If you
 * run the same analyses for many values, do this once first. messages is as for ohmic_circuit_from_text.
 */
ohmic_status ohmic_circuit_with_analyses(const ohmic_circuit *circuit, const char *analyses,
                                         ohmic_circuit **changed, ohmic_messages **messages);

/* ---- Running -------------------------------------------------------------------------------- */

/*
 * Gets the part that is done, from 0 to 1, about 20 times each second, and the pointer user of the
 * options. It is called in the thread that called Ohmic. Any answer but 0 stops the run.
 */
typedef int32_t (*ohmic_progress_fn)(double done, void *user);

/* How analyses run. Set size to sizeof(ohmic_run_options) and all that you do not need to 0. */
typedef struct ohmic_run_options {
    size_t size;
    /* The names of the signals to keep, beside the scale. With a signal_count of 0 all are kept. A name that
     * no result has gives a message, and a table that has none of the names keeps all of its signals. */
    const char *const *signals;
    size_t signal_count;
    /* How many threads a sweep uses. 0 means one for each core. Results do not depend on it. */
    size_t jobs;
    /* May be null. */
    ohmic_progress_fn progress;
    /* For the progress function. Ohmic does not look at it. */
    void *user;
    /* May be null. */
    const ohmic_stop *stop;
} ohmic_run_options;

/*
 * Runs analyses.
 *
 * analyses chooses them. Null means all of the netlist. Names such as "tran" choose those of the netlist
 * with this name, and "op" works for every netlist. Statements such as ".tran 1u 1m" take the place of
 * those of the netlist. Write one on each line. For a netlist with .step, use ohmic_circuit_sweep.
 *
 * options may be null.
 *
 * If an analysis fails, the others still run. The answer is OHMIC_SIMULATION, or OHMIC_STOPPED after a
 * stop, and results is NOT null: it has all rows up to the failure. ohmic_analysis_error and
 * ohmic_results_point_error tell what failed. So free the results in this case, too. Only if the stop
 * came before the first analysis began, results is null.
 */
ohmic_status ohmic_circuit_run(const ohmic_circuit *circuit, const char *analyses,
                               const ohmic_run_options *options, ohmic_results **results);

/* A name as in ohmic_value, with all its values in a sweep. */
typedef struct ohmic_axis {
    const char *name;
    const double *values;
    size_t count;
} ohmic_axis;

/*
 * Runs analyses for every combination of values, on several threads. The first axis varies fastest. Each
 * combination is a point of the results. The .step statements of the netlist multiply the points, except
 * for a parameter that is an axis. Without axes they are the sweep.
 *
 * The rest is as for ohmic_circuit_run.
 */
ohmic_status ohmic_circuit_sweep(const ohmic_circuit *circuit, const ohmic_axis *axes,
                                 size_t axis_count, const char *analyses,
                                 const ohmic_run_options *options, ohmic_results **results);

/*
 * The same for a list of points, such as random ones. values has name_count numbers for the first point,
 * then those for the second, and so on: name_count * point_count together.
 */
ohmic_status ohmic_circuit_sweep_points(const ohmic_circuit *circuit, const char *const *names,
                                        size_t name_count, const double *values,
                                        size_t point_count, const char *analyses,
                                        const ohmic_run_options *options, ohmic_results **results);

/* ---- Results -------------------------------------------------------------------------------- */

/* Frees the results with their analyses, tables, messages, texts and numbers. */
void ohmic_results_free(ohmic_results *results);

/* What there is to know about the results: warnings, each once. A part of the results. */
const ohmic_messages *ohmic_results_messages(const ohmic_results *results);

/* 1 after ohmic_circuit_run, and one for each combination after a sweep. */
size_t ohmic_results_point_count(const ohmic_results *results);
/* The values that differ from the circuit at a point. */
size_t ohmic_results_value_count(const ohmic_results *results, size_t point);
ohmic_status ohmic_results_value(const ohmic_results *results, size_t point, size_t index,
                                 const char **name, double *value);
/* The title of the .alter block that a point belongs to, or an empty text. */
const char *ohmic_results_point_name(const ohmic_results *results, size_t point);
/* Why nothing could run at a point, or an empty text. */
const char *ohmic_results_point_error(const ohmic_results *results, size_t point);

/* The analyses at a point, in the order of the netlist. */
size_t ohmic_results_analysis_count(const ohmic_results *results, size_t point);
const ohmic_analysis *ohmic_results_analysis(const ohmic_results *results, size_t point,
                                             size_t index);
/* The one with a name, such as "tran". If there are several, choose by number. */
const ohmic_analysis *ohmic_results_analysis_named(const ohmic_results *results, size_t point,
                                                   const char *name);

/* The name of the statement, such as "tran". */
const char *ohmic_analysis_name(const ohmic_analysis *analysis);
/* Why the analysis stopped early, or an empty text. */
const char *ohmic_analysis_error(const ohmic_analysis *analysis);

/* Most analyses have one table. .noise has "noise" and "integrated noise", for example. */
size_t ohmic_analysis_table_count(const ohmic_analysis *analysis);
const ohmic_table *ohmic_analysis_table(const ohmic_analysis *analysis, size_t index);
const ohmic_table *ohmic_analysis_table_named(const ohmic_analysis *analysis, const char *name);
/* The one table that has a signal such as "v(out)". */
const ohmic_table *ohmic_analysis_table_with(const ohmic_analysis *analysis, const char *signal);

/* The results of .meas. One without a value is NAN here, and a message says why. */
size_t ohmic_analysis_measurement_count(const ohmic_analysis *analysis);
ohmic_status ohmic_analysis_measurement(const ohmic_analysis *analysis, size_t index,
                                        const char **name, double *value);
/* The one with a name. Without a value the answer is OHMIC_NOT_FOUND. */
ohmic_status ohmic_analysis_measurement_named(const ohmic_analysis *analysis, const char *name,
                                              double *value);

/* What models write, as with $strobe in Verilog-A. */
size_t ohmic_analysis_output_count(const ohmic_analysis *analysis);
const char *ohmic_analysis_output(const ohmic_analysis *analysis, size_t index);

/* The results of .four. One without harmonics is left out, and a message says why. */
size_t ohmic_analysis_fourier_count(const ohmic_analysis *analysis);
const char *ohmic_analysis_fourier_signal(const ohmic_analysis *analysis, size_t index);
/*
 * The frequency of the fundamental in hertz, the mean value, and the total harmonic distortion in
 * percent, which is NAN without a fundamental.
 */
ohmic_status ohmic_analysis_fourier(const ohmic_analysis *analysis, size_t index,
                                    double *frequency, double *dc, double *distortion);
/* Arrays with count numbers, from the fundamental up. The phases are in degrees. */
ohmic_status ohmic_analysis_fourier_harmonics(const ohmic_analysis *analysis, size_t index,
                                              const double **frequencies,
                                              const double **magnitudes, const double **phases,
                                              size_t *count);

/* What the table holds, such as "tran" or "integrated noise". */
const char *ohmic_table_name(const ohmic_table *table);
/* How many values each signal has. */
size_t ohmic_table_row_count(const ohmic_table *table);
/* 1 if the analysis reached its end. Of the slices of a live analysis only the last one does. */
int32_t ohmic_table_is_complete(const ohmic_table *table);
/* 1 if the signals are complex numbers, as those of .ac. */
int32_t ohmic_table_is_complex(const ohmic_table *table);
/* 1 if the first signal is what the others depend on. .op has only single values. */
int32_t ohmic_table_has_scale(const ohmic_table *table);
/* The names of the signals. The scale comes first. */
size_t ohmic_table_signal_count(const ohmic_table *table);
const char *ohmic_table_signal_name(const ohmic_table *table, size_t index);
/* The unit of a signal, such as "V", or an empty text if it has none. */
const char *ohmic_table_unit(const ohmic_table *table, const char *signal);

/*
 * The next three functions give a pointer to the numbers of a signal, one for each row, and the number of
 * rows. Nothing is copied. Without rows the pointer is null.
 *
 * Time steps are not even: they are short where voltages change fast.
 */

/* The time, the frequency or the swept value: always real numbers. */
ohmic_status ohmic_table_scale(const ohmic_table *table, const double **values, size_t *rows);

/*
 * A real signal. Beside the names in the table, "v(a,b)" is a difference. In a complex table "vdb(out)",
 * "vm(out)", "vp(out)", "vr(out)" and "vi(out)" are decibels, magnitude, phase in radians, and the two
 * parts. "@m1[gm]" is a value inside a device, after op, dc and tran, if all signals were kept.
 * What is not in the table is computed at the first call and kept until the results are freed.
 */
ohmic_status ohmic_table_real(const ohmic_table *table, const char *signal, const double **values,
                              size_t *rows);

/*
 * A complex signal. values has 2 * rows numbers: the real and the imaginary part of the first row, then
 * those of the second. This is the layout of double complex.
 */
ohmic_status ohmic_table_complex(const ohmic_table *table, const char *signal,
                                 const double **values, size_t *rows);

/* ---- Step by step beside a program ---------------------------------------------------------- */

/* A source has this value at this time. */
typedef struct ohmic_point {
    double time;
    double value;
} ohmic_point;

/*
 * Begins a transient analysis that runs in slices beside your program. It computes the operating point and
 * waits at time zero.
 *
 * tran is a statement such as ".tran 100u 3600", or null for that of the netlist. If nobody knows the
 * end, choose a stop time that surely suffices, such as an hour. stop may be null. start may be null, or
 * gets results with the row at time zero, for you to free.
 */
ohmic_status ohmic_circuit_live(const ohmic_circuit *circuit, const char *tran,
                                const ohmic_stop *stop, ohmic_live **live, ohmic_results **start);

void ohmic_live_free(ohmic_live *live);

/*
 * Lets a source that is written with external, as in "Vpin a 0 external", follow these points, with
 * straight lines between them. Two values at one time are a jump. They replace what the source was told
 * for the time from the first of them on, and it keeps the last value. The times must not fall.
 */
ohmic_status ohmic_live_drive(ohmic_live *live, const char *source, const ohmic_point *points,
                              size_t count);

/* Changes the resistance in series with such a voltage source: 0 or more. INFINITY disconnects it. */
ohmic_status ohmic_live_set_resistance(ohmic_live *live, const char *source, double ohms);

/*
 * Goes on until exactly this time in seconds, or until the stop time if that comes first. A time that has
 * passed adds no rows. stop may be null.
 *
 * slice may be null, or gets results with one analysis and one table, which has the rows of this slice, and
 * with the new warnings. Free them. One slice after the other gives the whole waveform.
 *
 * .meas, .four and values such as "@m1[gm]" are not computed for slices.
 *
 * After an error of the simulation or a stop the analysis has ended, and the rows of the slice are lost.
 * With a stop handle that was stopped before the call nothing happens, and the analysis can go on.
 */
ohmic_status ohmic_live_go_on(ohmic_live *live, double until, const ohmic_stop *stop,
                              ohmic_results **slice);

/* The present time in seconds. */
ohmic_status ohmic_live_time(const ohmic_live *live, double *time);

/* Sets ended to 1 if the analysis is at its stop time, has failed or was stopped, and otherwise to 0. */
ohmic_status ohmic_live_has_ended(const ohmic_live *live, int32_t *ended);

/* The present value of a signal, such as "v(out)", "v(a,b)" or "i(vpin)". */
ohmic_status ohmic_live_value(const ohmic_live *live, const char *signal, double *value);

#ifdef __cplusplus
}
#endif

#endif
