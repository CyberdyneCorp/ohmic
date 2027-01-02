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
 * Numbers of points, analyses, tables and so on count from 0. Only the conditions and the random samples of
 * a specification count from 1, as in "ohmic verify", and 0 stands for none.
 *
 * Records. ohmic_verification_data_of and the other functions whose names end with _data_of give a pointer to a
 * struct with everything that was found: numbers, texts, and arrays of pointers to more structs, with their
 * counts beside them. Nothing is copied, and all of it belongs to the object that you asked. A number that
 * is missing is NAN, and a text or a struct that is missing is null, as is an array without elements. Later
 * versions may add members at the end of these structs. So use them where they are, through the pointers,
 * and do not copy them.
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
 * - using a text, an array or a record of Ohmic after its object was freed
 * - a function for progress or for rows that does not return in the ordinary way, but with longjmp or an
 *   exception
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
#define OHMIC_VERSION "0.5.0"

/*
 * The number of the interface between compiled programs and the library. Compare it with
 * ohmic_abi_version(). If they differ, compile the program again with the header that belongs to the
 * library.
 *
 * It changes when a program that was compiled before would no longer work: if a function or a member is gone
 * or means something else. It stays when something is added: functions, numbers in an enum, structs, and
 * members at the end of structs that begin with size or that Ohmic gives you. So a program runs with every
 * later library of the same number. With an earlier library the system does not find functions that are
 * newer, and options that are larger than the library knows give OHMIC_ARGUMENT.
 */
#define OHMIC_ABI_VERSION 1

/* What a function answers. Later versions may have more values. */
typedef int32_t ohmic_status;
enum {
    OHMIC_OK = 0,
    /* A call makes no sense, as with a null pointer or a parameter that does not exist. */
    OHMIC_ARGUMENT = 1,
    /* The text of the netlist, of an analysis or of a specification has errors, or a layout has. */
    OHMIC_NETLIST = 2,
    /* An analysis has no result, for example because it does not converge. */
    OHMIC_SIMULATION = 3,
    /* There is no such signal, analysis, table or measurement, or it has no value. */
    OHMIC_NOT_FOUND = 4,
    /* A file cannot be read or written. */
    OHMIC_FILE = 5,
    /* A stop handle, or a function for progress or rows, ended the work. */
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
/* Limits for measurements, and the netlist and the conditions that they are for. It never changes. */
typedef struct ohmic_specification ohmic_specification;
/* Whether a circuit keeps its limits, perhaps with values that a search has found. */
typedef struct ohmic_verification ohmic_verification;
/* Which part of a circuit matters how much. */
typedef struct ohmic_ranking ohmic_ranking;
/* What happens if one part fails. */
typedef struct ohmic_fault_report ohmic_fault_report;
/* How a layout differs from its schematic. */
typedef struct ohmic_comparison ohmic_comparison;
/* The circuit of a layout. */
typedef struct ohmic_extraction ohmic_extraction;

/* ---- Versions, errors and numbers ---------------------------------------------------------- */

/* The number to compare with OHMIC_ABI_VERSION. */
uint32_t ohmic_abi_version(void);

/* The version of the library, such as "0.5.0". */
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

/*
 * Sets the most threads that calculate for one call, in all later calls of the whole program: sweeps,
 * specifications, large circuits and layouts. 0 takes the limit away, as in the beginning. Results do not
 * depend on it. The member jobs of the options can ask for fewer threads, and not for more.
 *
 * Each call starts one more thread, which waits while the others calculate, and the thread that called
 * waits as well. Calls at the same time have their threads each.
 */
void ohmic_limit_threads(size_t most);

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
    OHMIC_ABOUT_TEST = 3,
    /* A layout, or the netlist of one. */
    OHMIC_ABOUT_LAYOUT = 4,
    /* The netlist that a layout is compared with. */
    OHMIC_ABOUT_SCHEMATIC = 5,
    /* The rules of a process or of a comparison. */
    OHMIC_ABOUT_RULES = 6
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
/* A place in a layout in micrometres. Most messages have none, and give OHMIC_NOT_FOUND. */
ohmic_status ohmic_messages_position(const ohmic_messages *messages, size_t index, double *x,
                                     double *y);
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
    /* How many threads a sweep uses. 0 means one for each core. Results do not depend on it. See also
     * ohmic_limit_threads. */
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
/* Why the analysis stopped early, or an empty text: "cancelled" after a stop. It has no measurements then. */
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

/* ---- Rows while they are computed ----------------------------------------------------------- */

/* What an ohmic_rows is about. */
enum {
    /* A new table. It has no rows yet. */
    OHMIC_ROWS_BEGIN = 1,
    /* More rows of the table. */
    OHMIC_ROWS_MORE = 2,
    /* The table is complete. This does not come if the analysis fails or is stopped. */
    OHMIC_ROWS_END = 3
};

/* News of a run. The struct and all that it points to are valid until your function returns. */
typedef struct ohmic_rows {
    int32_t event;
    /* 1 if the signals are complex numbers, as those of .ac. */
    int32_t is_complex;
    /* The number of the table in this run. Most analyses have one table, and .noise has two. */
    size_t table;
    /* What the table holds, such as "tran". */
    const char *name;
    /* The names of the signals, the scale first, and their units, which may be empty texts. They stay the
     * same, at the same place, from the beginning of a table until the next one begins. */
    const char *const *signals;
    const char *const *units;
    size_t signal_count;
    /* The number of the first row in values. At the end of a table it is the number of all rows. */
    size_t first;
    /* How many rows there are in values. */
    size_t count;
    /* The first row, then the second, and so on. A row has a number for each signal, or if they are complex
     * the real and the imaginary part of each. */
    const double *values;
} ohmic_rows;

/*
 * Gets rows in blocks, and the pointer user of ohmic_rows_options. Any answer but 0 stops the run, and it
 * is not called again.
 *
 * It is called in the thread that called Ohmic, like an ohmic_progress_fn and never at the same time. The
 * simulation goes on meanwhile in another thread, but waits if several blocks are not taken yet. The function
 * may call every function of Ohmic, also to run other analyses. It must return in the ordinary way.
 *
 * Blocks come about 20 times each second, or as soon as one is full. If a row takes long to compute, the few
 * before it may have to wait for it.
 */
typedef int32_t (*ohmic_rows_fn)(const ohmic_rows *rows, void *user);

/* What to do with rows. Set size to sizeof(ohmic_rows_options) and all that you do not need to 0. */
typedef struct ohmic_rows_options {
    size_t size;
    /* May be null. */
    ohmic_rows_fn function;
    /* For this function. Ohmic does not look at it. */
    void *user;
    /* The most rows that it gets at once. 0 leaves it to Ohmic, which takes up to half a megabyte. */
    size_t block_rows;
    /* A raw file that gets the rows while they are computed, as with "ohmic run -o". May be null. A file that
     * exists is replaced, but not one that the circuit was read from. */
    const char *raw_path;
    /* 1 writes its numbers as text. */
    int32_t raw_ascii;
    /* 1 leaves the rows out of the results, which then need no more memory for a longer run. */
    int32_t discard;
} ohmic_rows_options;

/*
 * Runs analyses as ohmic_circuit_run does, and passes their rows on meanwhile. Both options may be null.
 *
 * signals of ohmic_run_options chooses the signals for your function, the file and the results. Without it they
 * have all: unlike with "ohmic run -o", .save, .print and .plot of the netlist leave none out.
 *
 * After a stop or a failure, the results and the file have all rows that were computed until then, which may
 * be some more than your function got, but no values of .meas and .four, which need the whole analysis. With
 * discard the results have no tables, but after a complete run these values, computed from every row. The
 * signals that they need are kept in memory during the run. If the file cannot be written, the answer is
 * OHMIC_FILE.
 */
ohmic_status ohmic_circuit_run_rows(const ohmic_circuit *circuit, const char *analyses,
                                    const ohmic_run_options *options,
                                    const ohmic_rows_options *rows, ohmic_results **results);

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

/* ---- Specifications ------------------------------------------------------------------------- */

/* A set of values under which limits are checked. */
typedef struct ohmic_condition {
    /* The name of its .corner, or null. */
    const char *corner;
    /* The names of the values that differ from the netlist, and their numbers. */
    const char *const *names;
    const double *values;
    size_t value_count;
} ohmic_condition;

/* A .limit. */
typedef struct ohmic_limit {
    const char *measurement;
    /* For people, or an empty text. */
    const char *unit;
    /* Its line in the specification. */
    size_t line;
    /* NAN without such a bound. */
    double min;
    double max;
    double target;
} ohmic_limit;

/* A .variable. */
typedef struct ohmic_variable {
    const char *name;
    double min;
    double max;
    /* "linear", "log", or a series such as "E24". */
    const char *scale;
    /* What a search has found, and otherwise NAN. */
    double value;
} ohmic_variable;

/* What a specification asks for. */
typedef struct ohmic_specification_data {
    const char *title;
    /* The path of the netlist. */
    const char *netlist;
    /* The first one has the number 1 everywhere else. */
    const ohmic_condition *const *conditions;
    size_t condition_count;
    const ohmic_limit *const *limits;
    size_t limit_count;
    const ohmic_variable *const *variables;
    size_t variable_count;
    /* The most random samples, or 0 if there is no .samples. */
    size_t sample_count;
    /* How sure the interval of the yield is, such as 0.95. */
    double confidence;
    /* NAN if no sample may fail. */
    double required_yield;
} ohmic_specification_data;

/* How a specification is read. Set size to sizeof(ohmic_specification_options) and the rest to 0. */
typedef struct ohmic_specification_options {
    size_t size;
    /* Only for a text: its name in messages, in whose folder the netlist is looked for. */
    const char *path;
    /* As in ohmic_load_options. It goes before the one in the specification. */
    const char *dialect;
    /* Values in place of those of .param statements that the specification does not change itself. */
    const ohmic_value *parameters;
    size_t parameter_count;
    /* The seed of the random samples, if has_seed is not 0. */
    uint64_t seed;
    int32_t has_seed;
    /* May be null. */
    const ohmic_stop *stop;
} ohmic_specification_options;

/* Reads a specification from a text, with its netlist. options and messages are as for circuits. */
ohmic_status ohmic_specification_from_text(const char *text,
                                           const ohmic_specification_options *options,
                                           ohmic_specification **specification,
                                           ohmic_messages **messages);
/* The same for a file. */
ohmic_status ohmic_specification_from_file(const char *path,
                                           const ohmic_specification_options *options,
                                           ohmic_specification **specification,
                                           ohmic_messages **messages);
/* Results of the specification stay valid. */
void ohmic_specification_free(ohmic_specification *specification);
const ohmic_specification_data *ohmic_specification_data_of(
    const ohmic_specification *specification);

/* What came out for a limit, or for all of them. */
enum {
    /* It was not checked, as only some conditions were asked for. */
    OHMIC_NOT_CHECKED = 0,
    OHMIC_PASS = 1,
    OHMIC_MISSED = 2,
    /* There are too few samples to say. */
    OHMIC_UNDECIDED = 3
};

/* Why there are fewer samples than the specification asks for. */
enum {
    OHMIC_ALL_SAMPLES = 0,
    /* The interval of the yield is narrow enough. */
    OHMIC_YIELD_NARROW = 1,
    /* The yield is clearly too low. */
    OHMIC_YIELD_MISSED = 2,
    /* The yield is clearly high enough. */
    OHMIC_YIELD_REACHED = 3
};

/* The share of good samples. */
typedef struct ohmic_yield {
    size_t good;
    size_t samples;
    double share;
    /* What the true yield is likely to be. */
    double low;
    double high;
    /* Why there were no more samples. */
    int32_t stop;
} ohmic_yield;

/* What was measured at one point. */
typedef struct ohmic_finding {
    size_t condition;
    /* 0 without random samples. */
    uint64_t sample;
    /* NAN without a value, and then reason says why. */
    double value;
    /* The distance to the limit, negative beyond it. */
    double margin;
    const char *reason;
} ohmic_finding;

/* All results of a limit under one condition. */
typedef struct ohmic_tally {
    size_t condition;
    size_t points;
    size_t missed;
    /* Points with a value. Only these are in the mean and the standard deviation. */
    size_t measured;
    double mean;
    double std_dev;
    /* The process capability, or NAN. */
    double cpk;
    const ohmic_finding *worst;
} ohmic_tally;

typedef struct ohmic_limit_result {
    const ohmic_limit *limit;
    int32_t verdict;
    /* For this limit alone, or null without random samples. */
    const ohmic_yield *yield;
    const ohmic_finding *worst;
    /* One for each condition where the limit applies. */
    const ohmic_tally *const *tallies;
    size_t tally_count;
} ohmic_limit_result;

/* Why a search ended. */
enum {
    /* All limits hold, and nothing else was asked for. */
    OHMIC_SEARCH_MET = 1,
    /* Nothing near the best values is better. */
    OHMIC_SEARCH_SETTLED = 2,
    /* Every combination was tried. */
    OHMIC_SEARCH_EXHAUSTED = 3,
    /* The simulations were used up. */
    OHMIC_SEARCH_LIMIT = 4,
    OHMIC_SEARCH_INTERRUPTED = 5
};

/* What a search has found. */
typedef struct ohmic_optimum {
    /* 1 if every limit holds, and the measurement to minimize or maximize has a value. */
    int32_t passed;
    int32_t ending;
    /* How many sets of values were tried, and how many simulations that took. */
    size_t tried;
    size_t simulations;
    const ohmic_variable *const *variables;
    size_t variable_count;
    /* The measurement to minimize or maximize, or null. */
    const char *objective;
    const char *objective_unit;
    /* 1 to maximize, and 0 to minimize. */
    int32_t is_largest;
    /* Its worst value, and the condition where that is. */
    double objective_value;
    size_t objective_condition;
} ohmic_optimum;

/* Whether a circuit keeps its limits. */
typedef struct ohmic_verification_data {
    const ohmic_specification_data *specification;
    /* The document that "ohmic verify --json" or "ohmic optimize --json" writes. */
    const char *json;
    /* Only OHMIC_PASS means that the circuit is good. */
    int32_t verdict;
    /* 1 after a stop. The rest is about what was finished before. */
    int32_t interrupted;
    /* How many points were simulated, and how many of them failed as a whole. */
    size_t points;
    size_t failed_points;
    /* Null without random samples. */
    const ohmic_yield *yield;
    /* How often the run may have looked whether it can end early. */
    size_t looks;
    /* In the order of the specification. */
    const ohmic_limit_result *const *limits;
    size_t limit_count;
    /* The first points without any result, with the reasons. */
    const ohmic_finding *const *failures;
    size_t failure_count;
    /* Null after ohmic_specification_verify. */
    const ohmic_optimum *optimum;
} ohmic_verification_data;

/* What to verify. Set size to sizeof(ohmic_verify_options) and all that you do not need to 0. */
typedef struct ohmic_verify_options {
    size_t size;
    /* Run only the condition or the random sample with this number. 0 runs all. */
    size_t condition;
    uint64_t sample;
    /* The next four are as in ohmic_run_options. */
    size_t jobs;
    ohmic_progress_fn progress;
    void *user;
    const ohmic_stop *stop;
} ohmic_verify_options;

/*
 * Simulates the circuit under all conditions and with all random samples, and compares it with the limits.
 * options may be null.
 *
 * A limit that is missed is no error, and neither is a point that does not converge: look at verdict. After
 * a stop the answer is OHMIC_STOPPED, and verification is NOT null unless the stop came before there was
 * anything to tell: it has what was finished. This is also true for the next three functions.
 */
ohmic_status ohmic_specification_verify(const ohmic_specification *specification,
                                        const ohmic_verify_options *options,
                                        ohmic_verification **verification);

/* How to search. Set size to sizeof(ohmic_optimize_options) and all that you do not need to 0. */
typedef struct ohmic_optimize_options {
    size_t size;
    /* The most simulations. 0 means 200 sets of values, and 200 more for each variable. */
    size_t simulations;
    /* Chooses the places where the search looks, if has_seed is not 0. Otherwise the seed is 1. */
    uint64_t seed;
    int32_t has_seed;
    /* The next four are as in ohmic_run_options. */
    size_t jobs;
    ohmic_progress_fn progress;
    void *user;
    const ohmic_stop *stop;
} ohmic_optimize_options;

/* Looks for values of every .variable that keep the limits, and tells what the best ones give. */
ohmic_status ohmic_specification_optimize(const ohmic_specification *specification,
                                          const ohmic_optimize_options *options,
                                          ohmic_verification **verification);

void ohmic_verification_free(ohmic_verification *verification);
const ohmic_verification_data *ohmic_verification_data_of(const ohmic_verification *verification);
/* Warnings about the simulations, each once. A part of the verification. */
const ohmic_messages *ohmic_verification_messages(const ohmic_verification *verification);

/* Where a tolerance comes from. */
enum {
    /* A random function in the netlist. */
    OHMIC_FROM_NETLIST = 1,
    /* .tolerance in the specification. */
    OHMIC_FROM_SPECIFICATION = 2,
    /* Nobody gave one, so this is 1 %. */
    OHMIC_FROM_NOWHERE = 3
};

/* A part that can change. */
typedef struct ohmic_part {
    const char *name;
    double value;
    /* How far it can go in both directions, and its standard deviation. Both have the unit of the value, so
     * that a resistor of 1000 ohms with 1 % has the tolerance 10. */
    double tolerance;
    double std_dev;
    int32_t origin;
} ohmic_part;

/* What an effect is like. */
enum {
    OHMIC_EFFECT_LINEAR = 1,
    OHMIC_EFFECT_NOT_LINEAR = 2,
    /* Smaller than the error of the simulation. */
    OHMIC_EFFECT_LOST = 3,
    OHMIC_EFFECT_NONE = 4,
    /* There is no value with the part changed. */
    OHMIC_EFFECT_NO_VALUE = 5
};

/* What a part does to a measurement. */
typedef struct ohmic_effect {
    const ohmic_part *part;
    /* The change with the part at its upper and its lower end, or NAN with the reason. */
    double up;
    const char *up_reason;
    double down;
    const char *down_reason;
    int32_t state;
    /* Whether the sums count it. */
    int32_t counted;
    double std_dev;
    /* The part of the variance, from 0 to 1. */
    double share;
} ohmic_effect;

/* A measurement under one condition. */
typedef struct ohmic_effects {
    size_t condition;
    /* Without any change. NAN without a value, and then reason says why. */
    double value;
    const char *reason;
    /* The worst case downwards and upwards. */
    double lowest;
    double highest;
    /* From the worst case to the limit, negative beyond it. NAN without a limit. */
    double margin;
    /* Of all parts together. */
    double std_dev;
    /* The error of the simulation. */
    double error;
    /* 1 if the sums lack a part, as there was no result with it. */
    int32_t incomplete;
    /* The largest first. */
    const ohmic_effect *const *effects;
    size_t effect_count;
} ohmic_effects;

typedef struct ohmic_ranked {
    const char *measurement;
    const char *unit;
    /* Null without one. */
    const ohmic_limit *limit;
    /* The part whose tolerance to tighten first, or null if the worst case keeps the limit. */
    const ohmic_part *tighten_first;
    const ohmic_effects *const *conditions;
    size_t condition_count;
} ohmic_ranked;

typedef struct ohmic_ranking_data {
    const ohmic_specification_data *specification;
    /* The document that "ohmic rank --json" writes. */
    const char *json;
    /* 1 if every limit holds as long as nothing changes. */
    int32_t passed;
    int32_t interrupted;
    /* 1 if nobody gave tolerances, so that the sums count those of 1 %. */
    int32_t assumed;
    size_t simulations;
    const ohmic_part *const *parts;
    size_t part_count;
    /* Elements without a number that could change. */
    const char *const *unchanged;
    size_t unchanged_count;
    const ohmic_ranked *const *measurements;
    size_t measurement_count;
} ohmic_ranking_data;

/* How to rank. Set size to sizeof(ohmic_rank_options) and all that you do not need to 0. */
typedef struct ohmic_rank_options {
    size_t size;
    /* 1 ranks the parts for every .meas, and not only for those with a limit. */
    int32_t all;
    /* The next four are as in ohmic_run_options. */
    size_t jobs;
    ohmic_progress_fn progress;
    void *user;
    const ohmic_stop *stop;
} ohmic_rank_options;

/* Moves each part to both ends of its tolerance, one at a time, and tells which one matters most. */
ohmic_status ohmic_specification_rank(const ohmic_specification *specification,
                                      const ohmic_rank_options *options, ohmic_ranking **ranking);

void ohmic_ranking_free(ohmic_ranking *ranking);
const ohmic_ranking_data *ohmic_ranking_data_of(const ohmic_ranking *ranking);
/* As for a verification. */
const ohmic_messages *ohmic_ranking_messages(const ohmic_ranking *ranking);

/* What a fault does. */
enum {
    /* Every limit and every rating holds. */
    OHMIC_FAULT_KEPT = 1,
    OHMIC_FAULT_MISSED = 2,
    /* The limits hold, but a device uses more than its ratings allow. */
    OHMIC_FAULT_OVERLOAD = 3,
    /* There are no results that mean anything. */
    OHMIC_FAULT_NOT_KNOWN = 4
};

typedef struct ohmic_missed_limit {
    const ohmic_limit *limit;
    const ohmic_finding *finding;
} ohmic_missed_limit;

typedef struct ohmic_overload {
    const char *device;
    const char *rating;
    size_t condition;
    /* In percent. */
    double usage;
    double allowed;
} ohmic_overload;

/* A fault of one part. */
typedef struct ohmic_fault {
    /* Both are null for the circuit without a fault. */
    const char *part;
    /* Such as "open", "d-s short" or "+20 %". */
    const char *fault;
    int32_t outcome;
    /* 1 if there are results and every limit holds, so that no test of these limits finds the fault. */
    int32_t unnoticed;
    /* The largest distance beyond a limit or a rating, as a part of it. INFINITY for a limit without a value. */
    double beyond;
    const ohmic_missed_limit *const *missed;
    size_t missed_count;
    const ohmic_overload *const *overloads;
    size_t overload_count;
    /* The conditions without results, with the reasons. */
    const ohmic_finding *const *unknown;
    size_t unknown_count;
} ohmic_fault;

typedef struct ohmic_fault_report_data {
    const ohmic_specification_data *specification;
    /* The document that "ohmic faults --json" writes. */
    const char *json;
    /* 1 if every limit and rating holds, without a fault and with each of them. */
    int32_t passed;
    int32_t interrupted;
    /* Whether the netlist has .ratings, so that devices were compared with them. */
    int32_t has_ratings;
    /* How many faults there should be, which is more than fault_count after a stop, and how many
     * simulations there were. */
    size_t planned;
    size_t simulations;
    /* The resistances that stand for an open pin and for a short. */
    double open_ohms;
    double short_ohms;
    /* The circuit without a fault. */
    const ohmic_fault *nominal;
    /* The worst one first. */
    const ohmic_fault *const *faults;
    size_t fault_count;
    /* Parts that did not fail, by rule or by name. */
    const char *const *left_out;
    size_t left_out_count;
    /* Parts that did not drift, as their value is no number. */
    const char *const *without_drift;
    size_t without_drift_count;
} ohmic_fault_report_data;

/* How to try faults. Set size to sizeof(ohmic_faults_options) and all that you do not need to 0. */
typedef struct ohmic_faults_options {
    size_t size;
    /* The next four are as in ohmic_run_options. */
    size_t jobs;
    ohmic_progress_fn progress;
    void *user;
    const ohmic_stop *stop;
} ohmic_faults_options;

/* Opens and shorts the pins of each part, one fault at a time, as .faults in the specification says. */
ohmic_status ohmic_specification_faults(const ohmic_specification *specification,
                                        const ohmic_faults_options *options,
                                        ohmic_fault_report **report);

void ohmic_fault_report_free(ohmic_fault_report *report);
const ohmic_fault_report_data *ohmic_fault_report_data_of(const ohmic_fault_report *report);
/* As for a verification. */
const ohmic_messages *ohmic_fault_report_messages(const ohmic_fault_report *report);

/* ---- Layouts -------------------------------------------------------------------------------- */

/*
 * A layout in GDSII or OASIS, which may be compressed with gzip, or a netlist. Set size to
 * sizeof(ohmic_input) and all that you do not need to 0.
 */
typedef struct ohmic_input {
    size_t size;
    /* The file. With data it is only the name in messages, in whose folder a netlist looks for included
     * files. */
    const char *path;
    /* What would be in the file, with data_size bytes. Null reads the file. */
    const void *data;
    size_t data_size;
    /* The cell or subcircuit to look at. Null means the main circuit, or the only cell that no other one
     * uses. */
    const char *cell;
} ohmic_input;

/* How layouts are read and compared. Set size to sizeof(ohmic_layout_options) and the rest to 0. */
typedef struct ohmic_layout_options {
    size_t size;
    /* For a layout: "sky130", "gf180mcu", "sg13g2", or a file that says what its layers are. */
    const char *process;
    /* Nets of a layout whose pieces will be connected outside the cell, such as supplies. */
    const char *const *joined;
    size_t joined_count;
    /* What the layers do not tell, each written as "mim=1p0". */
    const char *const *choices;
    size_t choice_count;
    /* Files that say what devices are and how to compare them. Later rules win, and those in rules_text
     * are the last. */
    const char *const *rules;
    size_t rule_count;
    const char *rules_text;
    /* The program that both netlists were written for, as in ohmic_load_options. */
    const char *dialect;
    /* The next three are as in ohmic_run_options, but see ohmic_compare. */
    ohmic_progress_fn progress;
    void *user;
    const ohmic_stop *stop;
    /* 1 compares every device of the whole circuit, also in cells that both netlists repeat. The verdict is
     * the same with 0, and comes sooner. */
    int32_t flat;
    /* Files in SPICE with the cells that the schematic uses. For a netlist in Verilog they can also be in
     * Verilog. */
    const char *const *libraries;
    size_t library_count;
    /* Cells whose inside is not read, by name, such as "sg13g2_IOPad*". The texts of such a cell in a layout
     * are its pins, and only these are compared. */
    const char *const *black_boxes;
    size_t black_box_count;
} ohmic_layout_options;

/* A device of a layout. */
typedef struct ohmic_extracted_device {
    const char *model;
    /* The net at each pin. */
    const char *const *nets;
    size_t net_count;
    const char *const *size_names;
    const double *sizes;
    size_t size_count;
} ohmic_extracted_device;

/* The circuit of a layout. */
typedef struct ohmic_extraction_data {
    const char *cell;
    /* All of it as a netlist, which is what "ohmic extract" writes. */
    const char *netlist;
    const char *const *nets;
    size_t net_count;
    /* The nets that have a label. */
    const char *const *pins;
    size_t pin_count;
    /* A black box is a device with the name of its cell as the model, and the nets at its pins in the
     * order that the netlist has. */
    const ohmic_extracted_device *const *devices;
    size_t device_count;
    /* What was not read, in a few words each, such as "the inside of `ram`". */
    const char *const *not_checked;
    size_t not_checked_count;
} ohmic_extraction_data;

/* Whether two circuits are the same. */
enum {
    OHMIC_MATCH = 1,
    OHMIC_MISMATCH = 2,
    /* Too much looks alike. This counts as a mismatch. */
    OHMIC_MATCH_UNDECIDED = 3
};

/* In the next structs, the first element of an array with two is about the layout and the second about the
 * schematic. */

/* All devices with one model. */
typedef struct ohmic_device_class {
    const char *name;
    /* Such as "transistor" or "cell". */
    const char *kind;
    /* As they are in the netlists. */
    size_t drawn[2];
    /* After those in parallel and in series were joined. */
    size_t devices[2];
    /* How many a rule has left out. */
    size_t left_out[2];
    /* The names of sizes that were compared, and of those that were not. */
    const char *const *compared;
    size_t compared_count;
    const char *const *not_compared;
    size_t not_compared_count;
    /* 1 for a subcircuit with a definition whose inside was not compared. */
    int32_t only_pins;
} ohmic_device_class;

typedef struct ohmic_size_difference {
    const char *devices[2];
    const char *size;
    /* A size is a number, or NAN and a text. Without either it is not given. */
    double numbers[2];
    const char *texts[2];
} ohmic_size_difference;

/* A pin of the cell that is at another net, or connected only on one side, where the other is null. */
typedef struct ohmic_pin_difference {
    const char *pin;
    const char *nets[2];
} ohmic_pin_difference;

/* A net that is several on the other side. */
typedef struct ohmic_wrong_net {
    const char *net;
    const char *const *parts;
    size_t part_count;
} ohmic_wrong_net;

/* Two devices that are the same, but for a pin at another net. */
typedef struct ohmic_wrong_pin {
    const char *devices[2];
    const char *pin;
    const char *nets[2];
} ohmic_wrong_pin;

/* A device without a partner on the other side. */
typedef struct ohmic_lonely_device {
    const char *name;
    const char *model;
    /* How many devices of the netlist were joined into it. */
    size_t joined;
    /* The names of its pins, and the net at each. */
    const char *const *pins;
    const char *const *nets;
    size_t pin_count;
} ohmic_lonely_device;

/* A cell that was compared once for all its calls, with their numbers in the layout and the schematic. */
typedef struct ohmic_repeated_cell {
    const char *name;
    size_t calls[2];
} ohmic_repeated_cell;

/*
 * How a layout differs from its schematic. After a mismatch the lists have the most likely reasons: one
 * mistake can have several explanations.
 */
typedef struct ohmic_comparison_data {
    /* The document that "ohmic lvs --json" writes. */
    const char *json;
    int32_t verdict;
    /* How many of the messages are warnings. "ohmic lvs --strict" refuses a comparison that has any. */
    size_t warning_count;
    /* The circuit of the layout. Null if it was a netlist. */
    const ohmic_extraction_data *extraction;
    /* A main circuit has no name, so this is null. */
    const char *cells[2];
    size_t nets[2];
    /* Nets that had to be the same by name. With 0, no name of a pin was compared. */
    size_t named_nets;
    const ohmic_device_class *const *classes;
    size_t class_count;
    const ohmic_size_difference *const *sizes;
    size_t size_count;
    const ohmic_pin_difference *const *pins;
    size_t pin_count;
    /* Nets of the layout that are several in the schematic. */
    const ohmic_wrong_net *const *shorts;
    size_t short_count;
    /* Nets of the schematic that are several in the layout. */
    const ohmic_wrong_net *const *opens;
    size_t open_count;
    const ohmic_wrong_pin *const *wrong_pins;
    size_t wrong_pin_count;
    const ohmic_lonely_device *const *lonely_in_layout;
    size_t lonely_in_layout_count;
    const ohmic_lonely_device *const *lonely_in_schematic;
    size_t lonely_in_schematic_count;
    const ohmic_repeated_cell *const *compared_once;
    size_t compared_once_count;
    /* What the verdict does not cover, in a few words each, such as "the inside of `ram`". Read it after a
     * match. */
    const char *const *not_checked;
    size_t not_checked_count;
} ohmic_comparison_data;

/*
 * Compares a layout with its schematic, as "ohmic lvs" does. layout is a layout, or a netlist that a program
 * extracted from one, and schematic a netlist in SPICE or Verilog, or a schematic of KiCad.
 * options may be null for netlists.
 *
 * A mismatch is no error: the answer is OHMIC_OK, and verdict tells. If nothing could be compared, the
 * answer is OHMIC_NETLIST, and messages says why.
 *
 * messages may be null. Otherwise it gets a list of all errors and warnings, also after an error, unless the
 * call makes no sense. Free it with ohmic_messages_free. What is only a warning can still hide a
 * mistake, such as a device that is not connected: read them.
 *
 * Progress counts steps: reading, finding the devices, comparing. A stop ends the call before the next step,
 * so that finding the devices of a large layout, or comparing it, is not interrupted. Then there is no
 * comparison.
 */
ohmic_status ohmic_compare(const ohmic_input *layout, const ohmic_input *schematic,
                           const ohmic_layout_options *options, ohmic_comparison **comparison,
                           ohmic_messages **messages);

void ohmic_comparison_free(ohmic_comparison *comparison);
const ohmic_comparison_data *ohmic_comparison_data_of(const ohmic_comparison *comparison);
/* The same as the list that ohmic_compare gives, as a part of the comparison. */
const ohmic_messages *ohmic_comparison_messages(const ohmic_comparison *comparison);

/*
 * Finds the circuit of a layout, as "ohmic extract" does. The rest is as for ohmic_compare. Rules, libraries
 * and a dialect in the options are an error here.
 */
ohmic_status ohmic_extract(const ohmic_input *layout, const ohmic_layout_options *options,
                           ohmic_extraction **extraction, ohmic_messages **messages);

void ohmic_extraction_free(ohmic_extraction *extraction);
const ohmic_extraction_data *ohmic_extraction_data_of(const ohmic_extraction *extraction);
/* As for a comparison. */
const ohmic_messages *ohmic_extraction_messages(const ohmic_extraction *extraction);

#ifdef __cplusplus
}
#endif

#endif
