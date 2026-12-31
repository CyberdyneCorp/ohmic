/*
 * Ohmic, a circuit simulator that reads SPICE netlists: the interface for C++20.
 *
 * The guide has complete programs: https://cyberdynecorp.github.io/ohmic/docs/library/c/
 *
 *     auto circuit = ohmic::Circuit::from_file("filter.cir");
 *     auto results = circuit.run(".tran 10u 5m");
 *     auto tran = results.analysis("tran");
 *     std::span<const double> time = tran.scale(), output = tran.real("v(out)");
 *
 * All of this is in the header and calls ohmic.h, which says more about each function.
 *
 * Errors are exceptions: every function here can throw ohmic::Error, but for destructors and moves.
 *
 * Circuit, Results, Live and Stop own what they stand for. They can be moved but not copied, and one that
 * was moved from can only be destroyed or assigned to. Analysis, Table and every std::span are views: they
 * are valid for as long as the Results that they come from. Texts are copies.
 *
 * Several threads can use the same Circuit and the same Results at once, but only one a Live.
 */
#ifndef OHMIC_HPP
#define OHMIC_HPP

#include <complex>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <functional>
#include <initializer_list>
#include <memory>
#include <span>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

#include "ohmic.h"

namespace ohmic {

class Results;

enum class Status : std::int32_t {
    ok = OHMIC_OK,
    argument = OHMIC_ARGUMENT,
    netlist = OHMIC_NETLIST,
    simulation = OHMIC_SIMULATION,
    not_found = OHMIC_NOT_FOUND,
    file = OHMIC_FILE,
    stopped = OHMIC_STOPPED,
    busy = OHMIC_BUSY,
    internal = OHMIC_INTERNAL,
};

enum class Severity : std::int32_t { warning = OHMIC_WARNING, error = OHMIC_ERROR };

enum class About : std::int32_t {
    netlist = OHMIC_ABOUT_NETLIST,
    result = OHMIC_ABOUT_RESULT,
    test = OHMIC_ABOUT_TEST,
};

/* An error or a warning. */
struct Message {
    Severity severity{};
    About about{};
    /* Such as "E0202". Empty for messages about results. */
    std::string code;
    std::string text;
    /* Empty if there is no place. Line and column are 0 then. */
    std::string path;
    std::size_t line = 0;
    std::size_t column = 0;
    /* How to correct it, or empty. */
    std::string help;
    /* All of this in one line. */
    std::string full;
};

/* The one kind of exception that Ohmic throws. */
class Error : public std::runtime_error {
public:
    Error(Status status, const std::string &text) : std::runtime_error(text), status_(status) {}

    Status status() const noexcept { return status_; }
    /* The errors and warnings about a netlist, if the status is Status::netlist. */
    const std::vector<Message> &messages() const noexcept { return messages_; }
    /* What a run gave before it failed or was stopped. Null after other errors, and if the stop came before
     * the first analysis began. */
    const std::shared_ptr<const Results> &results() const noexcept { return results_; }

private:
    friend class Circuit;

    Status status_;
    std::vector<Message> messages_;
    std::shared_ptr<const Results> results_;
};

/* Names of parameters such as "r", or values of devices such as "r2[r]", with their numbers. */
using Values = std::vector<std::pair<std::string, double>>;

namespace detail {

struct Free {
    void operator()(ohmic_circuit *handle) const noexcept { ohmic_circuit_free(handle); }
    void operator()(ohmic_messages *handle) const noexcept { ohmic_messages_free(handle); }
    void operator()(ohmic_results *handle) const noexcept { ohmic_results_free(handle); }
    void operator()(ohmic_live *handle) const noexcept { ohmic_live_free(handle); }
    void operator()(ohmic_stop *handle) const noexcept { ohmic_stop_free(handle); }
};

template <typename T>
using Owned = std::unique_ptr<T, Free>;

inline Error last_error() {
    return Error(static_cast<Status>(ohmic_error_status()), ohmic_error_text());
}

inline void check(ohmic_status status) {
    if (status != OHMIC_OK) {
        throw last_error();
    }
}

/* For functions that return null after an error. */
template <typename T>
T *check(T *pointer) {
    if (pointer == nullptr) {
        throw last_error();
    }
    return pointer;
}

/* Calls a function that gives 0 after an error, but also when 0 is the answer. */
template <typename Function>
auto ask(Function function) {
    ohmic_error_clear();
    const auto answer = function();
    if (answer == 0) {
        check(ohmic_error_status());
    }
    return answer;
}

/* A text of C ends at its first zero byte, so what follows would be lost. */
inline const char *c_text(const std::string &text) {
    if (text.find('\0') != std::string::npos) {
        throw Error(Status::argument, "a text has a zero byte inside");
    }
    return text.c_str();
}

/* The same, where an empty text stands for the usual. */
inline const char *c_text_or_null(const std::string &text) {
    return text.empty() ? nullptr : c_text(text);
}

inline std::vector<Message> copy(const ohmic_messages *messages) {
    std::vector<Message> copied(ohmic_messages_count(messages));
    for (std::size_t index = 0; index < copied.size(); ++index) {
        copied[index] = Message{
            static_cast<Severity>(ohmic_messages_severity(messages, index)),
            static_cast<About>(ohmic_messages_about(messages, index)),
            check(ohmic_messages_code(messages, index)),
            check(ohmic_messages_text(messages, index)),
            check(ohmic_messages_path(messages, index)),
            ohmic_messages_line(messages, index),
            ohmic_messages_column(messages, index),
            check(ohmic_messages_help(messages, index)),
            check(ohmic_messages_full(messages, index)),
        };
    }
    return copied;
}

inline std::vector<ohmic_value> c_values(const Values &values) {
    std::vector<ohmic_value> made;
    made.reserve(values.size());
    for (const auto &[name, value] : values) {
        made.push_back({c_text(name), value});
    }
    return made;
}

/* A function for progress, and the exception that it threw. */
struct Progress {
    const std::function<void(double)> &function;
    std::exception_ptr thrown;
};

/* No exception may go through the library, so it waits here. */
extern "C" inline std::int32_t ohmic_hpp_progress(double done, void *user) noexcept {
    auto *progress = static_cast<Progress *>(user);
    if (progress->thrown) {
        return 1;
    }
    try {
        progress->function(done);
        return 0;
    } catch (...) {
        progress->thrown = std::current_exception();
        return 1;
    }
}

}  // namespace detail

/* The version of the library. */
inline std::string version() { return ohmic_version(); }

/* The name of a status, such as "not found". */
inline std::string status_name(Status status) {
    return ohmic_status_name(static_cast<ohmic_status>(status));
}

/* Reads a number with a SPICE suffix: "4.7k" is 4700. */
inline double parse_number(const std::string &text) {
    double value = 0;
    detail::check(ohmic_parse_number(detail::c_text(text), &value));
    return value;
}

/* Ends calculations from another thread. */
class Stop {
public:
    Stop() {
        ohmic_stop *made = nullptr;
        detail::check(ohmic_stop_new(&made));
        handle_.reset(made);
    }

    /* Everything that was given this object ends soon, now and later. */
    void request() const { detail::check(ohmic_stop_request(handle_.get())); }

    const ohmic_stop *handle() const noexcept { return handle_.get(); }

private:
    detail::Owned<ohmic_stop> handle_;
};

/* Signals over the same scale. A view of Results. */
class Table {
public:
    explicit Table(const ohmic_table *handle) : handle_(detail::check(handle)) {}

    /* What it holds, such as "tran" or "integrated noise". */
    std::string name() const { return detail::check(ohmic_table_name(handle_)); }
    std::size_t rows() const { return detail::ask([&] { return ohmic_table_row_count(handle_); }); }
    /* Whether the analysis reached its end. */
    bool is_complete() const { return detail::ask([&] { return ohmic_table_is_complete(handle_); }) != 0; }
    bool is_complex() const { return detail::ask([&] { return ohmic_table_is_complex(handle_); }) != 0; }
    bool has_scale() const { return detail::ask([&] { return ohmic_table_has_scale(handle_); }) != 0; }

    /* The names of the signals. The scale comes first. */
    std::vector<std::string> signals() const {
        std::vector<std::string> names(detail::ask([&] { return ohmic_table_signal_count(handle_); }));
        for (std::size_t index = 0; index < names.size(); ++index) {
            names[index] = detail::check(ohmic_table_signal_name(handle_, index));
        }
        return names;
    }

    /* Such as "V", or empty. */
    std::string unit(const std::string &signal) const {
        return detail::check(ohmic_table_unit(handle_, detail::c_text(signal)));
    }

    /* The time, the frequency or the swept value. */
    std::span<const double> scale() const {
        const double *values = nullptr;
        std::size_t rows = 0;
        detail::check(ohmic_table_scale(handle_, &values, &rows));
        return {values, rows};
    }

    /* A real signal, such as "v(out)", "v(a,b)" or "@m1[gm]", or "vdb(out)" in a complex table. */
    std::span<const double> real(const std::string &signal) const {
        const double *values = nullptr;
        std::size_t rows = 0;
        detail::check(ohmic_table_real(handle_, detail::c_text(signal), &values, &rows));
        return {values, rows};
    }

    /* A complex signal. */
    std::span<const std::complex<double>> complex(const std::string &signal) const {
        const double *values = nullptr;
        std::size_t rows = 0;
        detail::check(ohmic_table_complex(handle_, detail::c_text(signal), &values, &rows));
        /* The standard gives std::complex<double> the layout of two numbers side by side. */
        return {reinterpret_cast<const std::complex<double> *>(values), rows};
    }

    /* The value of a real signal in a table with one row, such as that of .op. */
    double value(const std::string &signal) const {
        const auto values = real(signal);
        if (values.size() != 1) {
            throw Error(Status::argument, "`" + signal + "` has " + std::to_string(values.size()) +
                                              " values and not one");
        }
        return values[0];
    }

    const ohmic_table *handle() const noexcept { return handle_; }

private:
    const ohmic_table *handle_;
};

/* The harmonics of a signal from a .four statement. The spans are views of Results. */
struct Fourier {
    std::string signal;
    /* Of the fundamental, in hertz. */
    double frequency = 0;
    double dc = 0;
    /* In percent, or NAN without a fundamental. */
    double distortion = 0;
    std::span<const double> frequencies;
    std::span<const double> magnitudes;
    /* In degrees. */
    std::span<const double> phases;
};

/* One analysis at one point. A view of Results. */
class Analysis {
public:
    explicit Analysis(const ohmic_analysis *handle) : handle_(detail::check(handle)) {}

    /* The name of the statement, such as "tran". */
    std::string name() const { return detail::check(ohmic_analysis_name(handle_)); }
    /* Why it stopped early, or empty. */
    std::string error() const { return detail::check(ohmic_analysis_error(handle_)); }

    std::vector<Table> tables() const {
        std::vector<Table> tables;
        const std::size_t count = detail::ask([&] { return ohmic_analysis_table_count(handle_); });
        tables.reserve(count);
        for (std::size_t index = 0; index < count; ++index) {
            tables.emplace_back(ohmic_analysis_table(handle_, index));
        }
        return tables;
    }

    /* The table with a name, such as "integrated noise". */
    Table table(const std::string &name) const {
        return Table(ohmic_analysis_table_named(handle_, detail::c_text(name)));
    }

    /* The one table that has a signal. */
    Table table_with(const std::string &signal) const {
        return Table(ohmic_analysis_table_with(handle_, detail::c_text(signal)));
    }

    /* The next four are those of the only table. With several, choose one first. */
    std::span<const double> scale() const { return only_table().scale(); }
    std::span<const double> real(const std::string &signal) const {
        return only_table().real(signal);
    }
    std::span<const std::complex<double>> complex(const std::string &signal) const {
        return only_table().complex(signal);
    }
    double value(const std::string &signal) const { return only_table().value(signal); }

    /* The result of a .meas statement. */
    double measurement(const std::string &name) const {
        double value = 0;
        detail::check(ohmic_analysis_measurement_named(handle_, detail::c_text(name), &value));
        return value;
    }

    /* All of them. One without a value is NAN, and a message says why. */
    Values measurements() const {
        Values measured(detail::ask([&] { return ohmic_analysis_measurement_count(handle_); }));
        for (std::size_t index = 0; index < measured.size(); ++index) {
            const char *name = nullptr;
            double value = 0;
            detail::check(ohmic_analysis_measurement(handle_, index, &name, &value));
            measured[index] = {name, value};
        }
        return measured;
    }

    /* What models write, as with $strobe in Verilog-A. */
    std::vector<std::string> output() const {
        std::vector<std::string> texts(detail::ask([&] { return ohmic_analysis_output_count(handle_); }));
        for (std::size_t index = 0; index < texts.size(); ++index) {
            texts[index] = detail::check(ohmic_analysis_output(handle_, index));
        }
        return texts;
    }

    /* The results of .four. */
    std::vector<Fourier> fourier() const {
        std::vector<Fourier> all(detail::ask([&] { return ohmic_analysis_fourier_count(handle_); }));
        for (std::size_t index = 0; index < all.size(); ++index) {
            Fourier &one = all[index];
            one.signal = detail::check(ohmic_analysis_fourier_signal(handle_, index));
            detail::check(
                ohmic_analysis_fourier(handle_, index, &one.frequency, &one.dc, &one.distortion));
            const double *frequencies = nullptr;
            const double *magnitudes = nullptr;
            const double *phases = nullptr;
            std::size_t count = 0;
            detail::check(ohmic_analysis_fourier_harmonics(handle_, index, &frequencies, &magnitudes,
                                                           &phases, &count));
            one.frequencies = {frequencies, count};
            one.magnitudes = {magnitudes, count};
            one.phases = {phases, count};
        }
        return all;
    }

    const ohmic_analysis *handle() const noexcept { return handle_; }

private:
    Table only_table() const {
        const std::size_t count = detail::ask([&] { return ohmic_analysis_table_count(handle_); });
        if (count != 1) {
            throw Error(Status::argument, "`" + name() + "` has " + std::to_string(count) +
                                              " tables; choose one with table()");
        }
        return Table(ohmic_analysis_table(handle_, 0));
    }

    const ohmic_analysis *handle_;
};

/* What analyses gave, at one point or at many. */
class Results {
public:
    /* Takes a handle that is not null, and frees it. */
    explicit Results(ohmic_results *handle) : handle_(handle) { detail::check(handle); }

    /* How many points there are: 1 after Circuit::run. */
    std::size_t size() const { return detail::ask([&] { return ohmic_results_point_count(handle_.get()); }); }

    /* Warnings about the results, each once. */
    std::vector<Message> messages() const {
        return detail::copy(detail::check(ohmic_results_messages(handle_.get())));
    }

    /* The analysis with a name, such as "tran". */
    Analysis analysis(const std::string &name, std::size_t point = 0) const & {
        return Analysis(
            ohmic_results_analysis_named(handle_.get(), point, detail::c_text(name)));
    }
    /* A view of a temporary object would be gone at once: keep the Results in a variable. */
    Analysis analysis(const std::string &name, std::size_t point = 0) const && = delete;

    /* All analyses at a point, in the order of the netlist. */
    std::vector<Analysis> analyses(std::size_t point = 0) const & {
        std::vector<Analysis> analyses;
        const std::size_t count =
            detail::ask([&] { return ohmic_results_analysis_count(handle_.get(), point); });
        analyses.reserve(count);
        for (std::size_t index = 0; index < count; ++index) {
            analyses.emplace_back(ohmic_results_analysis(handle_.get(), point, index));
        }
        return analyses;
    }
    std::vector<Analysis> analyses(std::size_t point = 0) const && = delete;

    /* The values that differ from the circuit at a point. */
    Values values(std::size_t point) const {
        Values values(detail::ask([&] { return ohmic_results_value_count(handle_.get(), point); }));
        for (std::size_t index = 0; index < values.size(); ++index) {
            const char *name = nullptr;
            double value = 0;
            detail::check(ohmic_results_value(handle_.get(), point, index, &name, &value));
            values[index] = {name, value};
        }
        return values;
    }

    /* The title of the .alter block that a point belongs to, or empty. */
    std::string point_name(std::size_t point) const {
        return detail::check(ohmic_results_point_name(handle_.get(), point));
    }

    /* Why nothing could run at a point, or empty. */
    std::string point_error(std::size_t point) const {
        return detail::check(ohmic_results_point_error(handle_.get(), point));
    }

    const ohmic_results *handle() const noexcept { return handle_.get(); }

private:
    detail::Owned<ohmic_results> handle_;
};

/* A source has this value at this time. */
using Point = ohmic_point;

/* A transient analysis that runs in slices beside your program. */
class Live {
public:
    /* Takes handles that are not null, and frees them. */
    Live(ohmic_live *handle, ohmic_results *start) : handle_(handle), start_(start) {
        detail::check(handle);
    }

    /* The row at time zero, and the warnings about it. */
    const Results &start() const noexcept { return start_; }

    /* Lets a source written with external follow these points, with straight lines between them. */
    void drive(const std::string &source, std::span<const Point> points) {
        detail::check(ohmic_live_drive(handle_.get(), detail::c_text(source), points.data(),
                                       points.size()));
    }
    void drive(const std::string &source, std::initializer_list<Point> points) {
        drive(source, std::span<const Point>(points.begin(), points.size()));
    }

    /* Changes the resistance in series with such a source. Infinity disconnects it. */
    void set_resistance(const std::string &source, double ohms) {
        detail::check(ohmic_live_set_resistance(handle_.get(), detail::c_text(source), ohms));
    }

    /* Goes on until exactly this time. The results have the rows of this slice. */
    Results go_on(double until, const Stop *stop = nullptr) {
        ohmic_results *slice = nullptr;
        detail::check(ohmic_live_go_on(handle_.get(), until,
                                       stop == nullptr ? nullptr : stop->handle(), &slice));
        return Results(slice);
    }

    /* The present time in seconds. */
    double time() const {
        double time = 0;
        detail::check(ohmic_live_time(handle_.get(), &time));
        return time;
    }

    bool has_ended() const {
        std::int32_t ended = 0;
        detail::check(ohmic_live_has_ended(handle_.get(), &ended));
        return ended != 0;
    }

    /* The present value of a signal, such as "v(out)". */
    double value(const std::string &signal) const {
        double value = 0;
        detail::check(ohmic_live_value(handle_.get(), detail::c_text(signal), &value));
        return value;
    }

    ohmic_live *handle() const noexcept { return handle_.get(); }

private:
    detail::Owned<ohmic_live> handle_;
    Results start_;
};

/* How a netlist is read. */
struct LoadOptions {
    /* The name of a text in messages, in whose folder included files are looked for. */
    std::string path{};
    /* "ngspice", "hspice", "pspice" or "ltspice". Empty leaves it to the netlist. */
    std::string dialect{};
    /* Values in place of those of .param statements. */
    Values parameters{};
    const Stop *stop = nullptr;
};

/* How analyses run. */
struct RunOptions {
    /* The signals to keep beside the scale. Empty keeps all. */
    std::vector<std::string> signals{};
    /* The threads of a sweep. 0 means one for each core. */
    std::size_t jobs = 0;
    /* Gets the part that is done, from 0 to 1, in the thread that called. An exception from it stops the
     * run and comes out of the call. */
    std::function<void(double)> progress{};
    const Stop *stop = nullptr;
};

/* A name as in Values, with all its values in a sweep. */
using Axis = std::pair<std::string, std::vector<double>>;

/* A list of points for a sweep, such as random ones. */
struct Points {
    std::vector<std::string> names;
    /* A value for each name for the first point, then those for the second, and so on. */
    std::vector<double> values;
};

/* A netlist that was read. It never changes. */
class Circuit {
public:
    /* Reads a text, whose first line is the title. */
    static Circuit from_text(const std::string &text, const LoadOptions &options = {}) {
        return load(ohmic_circuit_from_text, text, options);
    }

    /* Reads a netlist, or a schematic of KiCad (.kicad_sch). */
    static Circuit from_file(const std::string &path, const LoadOptions &options = {}) {
        return load(ohmic_circuit_from_file, path, options);
    }

    std::string title() const { return detail::check(ohmic_circuit_title(handle_.get())); }
    /* The program whose language the netlist is read in. */
    std::string dialect() const { return detail::check(ohmic_circuit_dialect(handle_.get())); }

    /* Warnings about the netlist. */
    const std::vector<Message> &messages() const noexcept { return messages_; }

    /* The names of the analyses that the netlist asks for. */
    std::vector<std::string> analyses() const {
        std::vector<std::string> names(
            detail::ask([&] { return ohmic_circuit_analysis_count(handle_.get()); }));
        for (std::size_t index = 0; index < names.size(); ++index) {
            names[index] = detail::check(ohmic_circuit_analysis_name(handle_.get(), index));
        }
        return names;
    }

    /* The values of all .param statements, and temper, the temperature in degrees Celsius. */
    Values parameters() const {
        Values values(detail::ask([&] { return ohmic_circuit_parameter_count(handle_.get()); }));
        for (std::size_t index = 0; index < values.size(); ++index) {
            const char *name = nullptr;
            double value = 0;
            detail::check(ohmic_circuit_parameter(handle_.get(), index, &name, &value));
            values[index] = {name, value};
        }
        return values;
    }

    /* This circuit with other values. */
    Circuit with_values(const Values &values) const {
        const auto given = detail::c_values(values);
        return make([&](ohmic_circuit **changed, ohmic_messages **messages) {
            return ohmic_circuit_with_values(handle_.get(), given.data(), given.size(), changed,
                                             messages);
        });
    }

    /* This circuit with other analyses, such as ".tran 1u 1m", one on each line. */
    Circuit with_analyses(const std::string &analyses) const {
        const char *text = detail::c_text(analyses);
        return make([&](ohmic_circuit **changed, ohmic_messages **messages) {
            return ohmic_circuit_with_analyses(handle_.get(), text, changed, messages);
        });
    }

    /* Runs analyses: names, statements, or all of the netlist if the text is empty. */
    Results run(const std::string &analyses = {}, const RunOptions &options = {}) const {
        const char *text = detail::c_text_or_null(analyses);
        return start(options, [&](const ohmic_run_options *given, ohmic_results **results) {
            return ohmic_circuit_run(handle_.get(), text, given, results);
        });
    }

    /* Runs analyses for every combination of values. The first axis varies fastest. */
    Results sweep(const std::vector<Axis> &axes, const std::string &analyses = {},
                  const RunOptions &options = {}) const {
        std::vector<ohmic_axis> given_axes;
        given_axes.reserve(axes.size());
        for (const auto &[name, values] : axes) {
            given_axes.push_back({detail::c_text(name), values.data(), values.size()});
        }
        const char *text = detail::c_text_or_null(analyses);
        return start(options, [&](const ohmic_run_options *given, ohmic_results **results) {
            return ohmic_circuit_sweep(handle_.get(), given_axes.data(), given_axes.size(), text,
                                       given, results);
        });
    }

    /* The same for a list of points. */
    Results sweep_points(const Points &points, const std::string &analyses = {},
                         const RunOptions &options = {}) const {
        const auto names = c_texts(points.names);
        if (names.empty() || points.values.size() % names.size() != 0) {
            throw Error(Status::argument, "every point needs one value for each name");
        }
        const char *text = detail::c_text_or_null(analyses);
        return start(options, [&](const ohmic_run_options *given, ohmic_results **results) {
            return ohmic_circuit_sweep_points(handle_.get(), names.data(), names.size(),
                                              points.values.data(),
                                              points.values.size() / names.size(), text, given,
                                              results);
        });
    }

    /* Begins a transient analysis such as ".tran 100u 3600", or that of the netlist, which waits at
     * time zero. */
    Live live(const std::string &tran = {}, const Stop *stop = nullptr) const {
        ohmic_live *live = nullptr;
        ohmic_results *start = nullptr;
        detail::check(ohmic_circuit_live(handle_.get(), detail::c_text_or_null(tran),
                                         stop == nullptr ? nullptr : stop->handle(), &live,
                                         &start));
        return Live(live, start);
    }

    const ohmic_circuit *handle() const noexcept { return handle_.get(); }

private:
    Circuit(ohmic_circuit *handle, std::vector<Message> messages)
        : handle_(handle), messages_(std::move(messages)) {}

    using Load = decltype(&ohmic_circuit_from_text);

    static Circuit load(Load function, const std::string &source, const LoadOptions &options) {
        if (ohmic_abi_version() != OHMIC_ABI_VERSION) {
            throw Error(Status::argument, "the header ohmic.h does not belong to this library, "
                                          "which is version " + version());
        }
        const auto parameters = detail::c_values(options.parameters);
        ohmic_load_options given{};
        given.size = sizeof given;
        given.path = detail::c_text_or_null(options.path);
        given.dialect = detail::c_text_or_null(options.dialect);
        given.parameters = parameters.data();
        given.parameter_count = parameters.size();
        given.stop = options.stop == nullptr ? nullptr : options.stop->handle();
        const char *text = detail::c_text(source);
        return make([&](ohmic_circuit **circuit, ohmic_messages **messages) {
            return function(text, &given, circuit, messages);
        });
    }

    /* Calls a function that gives a circuit and messages. */
    template <typename Function>
    static Circuit make(Function function) {
        ohmic_circuit *made = nullptr;
        ohmic_messages *said = nullptr;
        const ohmic_status status = function(&made, &said);
        const detail::Owned<ohmic_messages> messages(said);
        detail::Owned<ohmic_circuit> circuit(made);
        if (status != OHMIC_OK) {
            Error error = detail::last_error();
            if (messages) {
                error.messages_ = detail::copy(messages.get());
            }
            throw error;
        }
        auto copied = detail::copy(messages.get());
        return Circuit(circuit.release(), std::move(copied));
    }

    static std::vector<const char *> c_texts(const std::vector<std::string> &texts) {
        std::vector<const char *> made;
        made.reserve(texts.size());
        for (const std::string &text : texts) {
            made.push_back(detail::c_text(text));
        }
        return made;
    }

    /* Calls a function that runs something. */
    template <typename Function>
    static Results start(const RunOptions &options, Function function) {
        const auto signals = c_texts(options.signals);
        detail::Progress progress{options.progress, nullptr};
        ohmic_run_options given{};
        given.size = sizeof given;
        given.signals = signals.data();
        given.signal_count = signals.size();
        given.jobs = options.jobs;
        given.progress = options.progress ? detail::ohmic_hpp_progress : nullptr;
        given.user = &progress;
        given.stop = options.stop == nullptr ? nullptr : options.stop->handle();
        ohmic_results *made = nullptr;
        const ohmic_status status = function(&given, &made);
        detail::Owned<ohmic_results> results(made);
        if (progress.thrown) {
            std::rethrow_exception(progress.thrown);
        }
        if (status != OHMIC_OK) {
            Error error = detail::last_error();
            if (results) {
                error.results_ = std::make_shared<const Results>(results.release());
            }
            throw error;
        }
        return Results(results.release());
    }

    detail::Owned<ohmic_circuit> handle_;
    std::vector<Message> messages_;
};

}  // namespace ohmic

#endif
