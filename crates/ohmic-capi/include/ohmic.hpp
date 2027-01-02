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
 * Circuit, Results, Live, Stop, Specification and what it finds, Comparison and Extraction own what they
 * stand for. They can be moved but not copied, and one that was moved from can only be destroyed or assigned
 * to. Analysis, Table and every std::span are views: they are valid for as long as the Results that they come
 * from, and so are the structs behind -> for as long as their owner. Texts are copies, but in these structs.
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
#include <optional>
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
    layout = OHMIC_ABOUT_LAYOUT,
    schematic = OHMIC_ABOUT_SCHEMATIC,
    rules = OHMIC_ABOUT_RULES,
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
    /* A place in a layout in micrometres. */
    std::optional<std::pair<double, double>> position;
};

namespace detail {
struct Maker;
}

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
    friend struct detail::Maker;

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
    void operator()(ohmic_specification *handle) const noexcept { ohmic_specification_free(handle); }
    void operator()(ohmic_verification *handle) const noexcept { ohmic_verification_free(handle); }
    void operator()(ohmic_ranking *handle) const noexcept { ohmic_ranking_free(handle); }
    void operator()(ohmic_fault_report *handle) const noexcept { ohmic_fault_report_free(handle); }
    void operator()(ohmic_comparison *handle) const noexcept { ohmic_comparison_free(handle); }
    void operator()(ohmic_extraction *handle) const noexcept { ohmic_extraction_free(handle); }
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

inline std::vector<const char *> c_texts(const std::vector<std::string> &texts) {
    std::vector<const char *> made;
    made.reserve(texts.size());
    for (const std::string &text : texts) {
        made.push_back(c_text(text));
    }
    return made;
}

/* The place of a message in a layout, if it has one. */
inline std::optional<std::pair<double, double>> position(const ohmic_messages *messages,
                                                         std::size_t index) {
    double x = 0;
    double y = 0;
    const ohmic_status status = ohmic_messages_position(messages, index, &x, &y);
    if (status == OHMIC_NOT_FOUND) {
        return std::nullopt;
    }
    check(status);
    return std::pair(x, y);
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
            position(messages, index),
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

/* A function for rows, and the exception that it threw. */
struct RowTaker {
    const std::function<bool(const ohmic_rows &)> &function;
    std::exception_ptr thrown;
};

extern "C" inline std::int32_t ohmic_hpp_rows(const ohmic_rows *rows, void *user) noexcept {
    auto *taker = static_cast<RowTaker *>(user);
    try {
        return taker->function(*rows) ? 0 : 1;
    } catch (...) {
        taker->thrown = std::current_exception();
        return 1;
    }
}

inline void rethrow(const std::exception_ptr &thrown) {
    if (thrown) {
        std::rethrow_exception(thrown);
    }
}

/* Calls functions that give a handle and more. */
struct Maker {
    /* One that gives messages, too. They go into copied, or into the exception. */
    template <typename Handle, typename Function>
    static Owned<Handle> make(std::vector<Message> &copied, Function function) {
        Handle *made = nullptr;
        ohmic_messages *said = nullptr;
        const ohmic_status status = function(&made, &said);
        const Owned<ohmic_messages> messages(said);
        Owned<Handle> handle(made);
        if (status != OHMIC_OK) {
            Error error = last_error();
            if (messages) {
                error.messages_ = copy(messages.get());
            }
            throw error;
        }
        copied = copy(messages.get());
        return handle;
    }

    static Error with_results(Error error, std::shared_ptr<const Results> results) {
        error.results_ = std::move(results);
        return error;
    }
};

inline void check_library() {
    if (ohmic_abi_version() != OHMIC_ABI_VERSION) {
        throw Error(Status::argument, std::string("the header ohmic.h does not belong to this library, "
                                                  "which is version ") + ohmic_version());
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

/* Sets the most threads that calculate for one call, in the whole program. 0 takes the limit away. */
inline void limit_threads(std::size_t most) { ohmic_limit_threads(most); }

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

/* What to do with rows while they are computed. */
struct RowsOptions {
    /* Gets news of a table, in the thread that called. The struct is gone after the call. The answer false
     * stops the run, and so does an exception, which comes out of the call. */
    std::function<bool(const ohmic_rows &)> function{};
    /* The most rows at once. 0 leaves it to Ohmic. */
    std::size_t block_rows = 0;
    /* A raw file for the rows, or empty. */
    std::string raw_path{};
    bool raw_ascii = false;
    /* Whether the results are left without tables. */
    bool discard = false;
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

    /* The same, and passes the rows on while they are computed. After a stop it throws an Error, whose
     * results() has the rows so far. */
    Results run_rows(const RowsOptions &rows, const std::string &analyses = {},
                     const RunOptions &options = {}) const {
        detail::RowTaker taker{rows.function, nullptr};
        ohmic_rows_options given_rows{};
        given_rows.size = sizeof given_rows;
        given_rows.function = rows.function ? detail::ohmic_hpp_rows : nullptr;
        given_rows.user = &taker;
        given_rows.block_rows = rows.block_rows;
        given_rows.raw_path = detail::c_text_or_null(rows.raw_path);
        given_rows.raw_ascii = rows.raw_ascii ? 1 : 0;
        given_rows.discard = rows.discard ? 1 : 0;
        const char *text = detail::c_text_or_null(analyses);
        return start(
            options,
            [&](const ohmic_run_options *given, ohmic_results **results) {
                return ohmic_circuit_run_rows(handle_.get(), text, given, &given_rows, results);
            },
            &taker.thrown);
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
        const auto names = detail::c_texts(points.names);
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
        detail::check_library();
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
        std::vector<Message> copied;
        auto circuit = detail::Maker::make<ohmic_circuit>(copied, function);
        return Circuit(circuit.release(), std::move(copied));
    }

    /* Calls a function that runs something. */
    template <typename Function>
    static Results start(const RunOptions &options, Function function,
                         const std::exception_ptr *thrown = nullptr) {
        const auto signals = detail::c_texts(options.signals);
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
        detail::rethrow(progress.thrown);
        if (thrown != nullptr) {
            detail::rethrow(*thrown);
        }
        if (status != OHMIC_OK) {
            Error error = detail::last_error();
            if (!results) {
                throw error;
            }
            throw detail::Maker::with_results(
                std::move(error), std::make_shared<const Results>(results.release()));
        }
        return Results(results.release());
    }

    detail::Owned<ohmic_circuit> handle_;
    std::vector<Message> messages_;
};

/* The elements of an array in a struct, as in list(found->limits, found->limit_count). */
template <typename T>
std::span<const T> list(const T *first, std::size_t count) {
    return {first, count};
}

/* Something that was found: a struct of ohmic.h with everything in it, which -> reads, and messages. */
template <typename Handle, typename Data, const Data *(*data_of)(const Handle *),
          const ohmic_messages *(*messages_of)(const Handle *)>
class Found {
public:
    /* Takes a handle that is not null, and frees it. */
    explicit Found(Handle *handle) : handle_(detail::check(handle)), data_(detail::check(data_of(handle))) {}

    /* The struct and all that it points to are valid for as long as this object, also after it was moved. */
    const Data &operator*() const noexcept { return *data_; }
    const Data *operator->() const noexcept { return data_; }

    /* Warnings, each once. */
    std::vector<Message> messages() const {
        return detail::copy(detail::check(messages_of(handle_.get())));
    }

    const Handle *handle() const noexcept { return handle_.get(); }

private:
    detail::Owned<Handle> handle_;
    const Data *data_;
};

/* Whether a circuit keeps its limits. */
using Verification = Found<ohmic_verification, ohmic_verification_data, ohmic_verification_data_of,
                           ohmic_verification_messages>;
/* Which part matters how much. */
using Ranking = Found<ohmic_ranking, ohmic_ranking_data, ohmic_ranking_data_of, ohmic_ranking_messages>;
/* What happens if one part fails. */
using FaultReport = Found<ohmic_fault_report, ohmic_fault_report_data, ohmic_fault_report_data_of,
                          ohmic_fault_report_messages>;
/* How a layout differs from its schematic. */
using Comparison = Found<ohmic_comparison, ohmic_comparison_data, ohmic_comparison_data_of,
                         ohmic_comparison_messages>;
/* The circuit of a layout. */
using Extraction = Found<ohmic_extraction, ohmic_extraction_data, ohmic_extraction_data_of,
                         ohmic_extraction_messages>;

/* How long work is followed, and what ends it. */
struct WorkOptions {
    /* The threads. 0 means one for each core. */
    std::size_t jobs = 0;
    /* As in RunOptions. */
    std::function<void(double)> progress{};
    const Stop *stop = nullptr;
};

/* How a specification is read. */
struct SpecificationOptions {
    /* The name of a text in messages, in whose folder the netlist is looked for. */
    std::string path{};
    std::string dialect{};
    /* Values in place of those of .param statements that the specification does not change itself. */
    Values parameters{};
    /* The seed of the random samples in place of that of the specification. */
    std::optional<std::uint64_t> seed{};
    const Stop *stop = nullptr;
};

/* Limits for measurements, and the netlist and the conditions that they are for. It never changes. */
class Specification {
public:
    static Specification from_text(const std::string &text, const SpecificationOptions &options = {}) {
        return load(ohmic_specification_from_text, text, options);
    }
    static Specification from_file(const std::string &path, const SpecificationOptions &options = {}) {
        return load(ohmic_specification_from_file, path, options);
    }

    const ohmic_specification_data &operator*() const noexcept { return *data_; }
    const ohmic_specification_data *operator->() const noexcept { return data_; }

    /* Warnings about the specification and its netlist. */
    const std::vector<Message> &messages() const noexcept { return messages_; }

    /*
     * The next four find out something. A limit that is missed is no error. After a stop with options.stop
     * there is no exception, unless it came before there was anything to tell: interrupted in the struct is 1,
     * and the rest is about what was finished.
     */

    /* Checks all limits, or only under the condition or with the random sample that has this number. */
    Verification verify(const WorkOptions &options = {}, std::size_t condition = 0,
                        std::uint64_t sample = 0) const {
        ohmic_verify_options given{};
        given.condition = condition;
        given.sample = sample;
        return start<Verification, ohmic_verification>(ohmic_specification_verify, given, options);
    }

    /* Looks for values of every .variable that keep the limits. 0 simulations mean the usual number. */
    Verification optimize(const WorkOptions &options = {}, std::size_t simulations = 0,
                          std::uint64_t seed = 1) const {
        ohmic_optimize_options given{};
        given.simulations = simulations;
        given.seed = seed;
        given.has_seed = 1;
        return start<Verification, ohmic_verification>(ohmic_specification_optimize, given, options);
    }

    /* Ranks the parts, for every .meas if all is true. */
    Ranking rank(const WorkOptions &options = {}, bool all = false) const {
        ohmic_rank_options given{};
        given.all = all ? 1 : 0;
        return start<Ranking, ohmic_ranking>(ohmic_specification_rank, given, options);
    }

    /* Opens and shorts the pins of each part, one fault at a time. */
    FaultReport faults(const WorkOptions &options = {}) const {
        ohmic_faults_options given{};
        return start<FaultReport, ohmic_fault_report>(ohmic_specification_faults, given, options);
    }

    const ohmic_specification *handle() const noexcept { return handle_.get(); }

private:
    Specification(detail::Owned<ohmic_specification> handle, std::vector<Message> messages)
        : handle_(std::move(handle)), data_(detail::check(ohmic_specification_data_of(handle_.get()))),
          messages_(std::move(messages)) {}

    using Load = decltype(&ohmic_specification_from_text);

    static Specification load(Load function, const std::string &source,
                              const SpecificationOptions &options) {
        detail::check_library();
        const auto parameters = detail::c_values(options.parameters);
        ohmic_specification_options given{};
        given.size = sizeof given;
        given.path = detail::c_text_or_null(options.path);
        given.dialect = detail::c_text_or_null(options.dialect);
        given.parameters = parameters.data();
        given.parameter_count = parameters.size();
        given.seed = options.seed.value_or(0);
        given.has_seed = options.seed ? 1 : 0;
        given.stop = options.stop == nullptr ? nullptr : options.stop->handle();
        const char *text = detail::c_text(source);
        std::vector<Message> copied;
        auto made = detail::Maker::make<ohmic_specification>(
            copied, [&](ohmic_specification **specification, ohmic_messages **messages) {
                return function(text, &given, specification, messages);
            });
        return Specification(std::move(made), std::move(copied));
    }

    template <typename Found, typename Handle, typename Given>
    Found start(ohmic_status (*function)(const ohmic_specification *, const Given *, Handle **),
                Given given, const WorkOptions &options) const {
        detail::Progress progress{options.progress, nullptr};
        given.size = sizeof given;
        given.jobs = options.jobs;
        given.progress = options.progress ? detail::ohmic_hpp_progress : nullptr;
        given.user = &progress;
        given.stop = options.stop == nullptr ? nullptr : options.stop->handle();
        Handle *made = nullptr;
        const ohmic_status status = function(handle_.get(), &given, &made);
        detail::Owned<Handle> owned(made);
        detail::rethrow(progress.thrown);
        if (!owned) {
            detail::check(status);
        }
        return Found(owned.release());
    }

    detail::Owned<ohmic_specification> handle_;
    const ohmic_specification_data *data_;
    std::vector<Message> messages_;
};

/* A layout or a netlist. */
struct Input {
    /* The file, or the name in messages of what is in data. */
    std::string path{};
    /* What would be in the file. Without a value the file is read. */
    std::optional<std::string> data{};
    /* The cell to look at. Empty means the main circuit, or the only cell that no other one uses. */
    std::string cell{};
};

/* How layouts are read and compared. */
struct LayoutOptions {
    /* "sky130", "gf180mcu", "sg13g2", or a file that says what the layers are. */
    std::string process{};
    /* Nets whose pieces will be connected outside the cell. */
    std::vector<std::string> joined{};
    /* What the layers do not tell, each written as "mim=1p0". */
    std::vector<std::string> choices{};
    /* Files with rules for the comparison, and more of them as a text. */
    std::vector<std::string> rules{};
    std::string rules_text{};
    std::string dialect{};
    /* Compare every device of the whole circuit, also in cells that both netlists repeat. */
    bool flat = false;
    /* Files with the cells that the schematic uses, in SPICE, or in Verilog for a netlist in Verilog. */
    std::vector<std::string> libraries{};
    /* Cells whose inside is not read, by name, such as "sg13g2_IOPad*". */
    std::vector<std::string> black_boxes{};
    /* As in RunOptions. */
    std::function<void(double)> progress{};
    const Stop *stop = nullptr;
};

namespace detail {

inline ohmic_input c_input(const Input &input) {
    ohmic_input given{};
    given.size = sizeof given;
    given.path = c_text_or_null(input.path);
    given.data = input.data ? input.data->data() : nullptr;
    given.data_size = input.data ? input.data->size() : 0;
    given.cell = c_text_or_null(input.cell);
    return given;
}

/* Calls a function that looks at a layout. */
template <typename Found, typename Handle, typename Function>
Found look(const LayoutOptions &options, Function function) {
    check_library();
    const auto joined = c_texts(options.joined);
    const auto choices = c_texts(options.choices);
    const auto rules = c_texts(options.rules);
    const auto libraries = c_texts(options.libraries);
    const auto black_boxes = c_texts(options.black_boxes);
    Progress progress{options.progress, nullptr};
    ohmic_layout_options given{};
    given.size = sizeof given;
    given.process = c_text_or_null(options.process);
    given.joined = joined.data();
    given.joined_count = joined.size();
    given.choices = choices.data();
    given.choice_count = choices.size();
    given.rules = rules.data();
    given.rule_count = rules.size();
    given.rules_text = c_text_or_null(options.rules_text);
    given.dialect = c_text_or_null(options.dialect);
    given.flat = options.flat ? 1 : 0;
    given.libraries = libraries.data();
    given.library_count = libraries.size();
    given.black_boxes = black_boxes.data();
    given.black_box_count = black_boxes.size();
    given.progress = options.progress ? ohmic_hpp_progress : nullptr;
    given.user = &progress;
    given.stop = options.stop == nullptr ? nullptr : options.stop->handle();
    /* Found has the messages, too. */
    std::vector<Message> copied;
    try {
        auto made = Maker::make<Handle>(copied, [&](Handle **handle, ohmic_messages **messages) {
            return function(&given, handle, messages);
        });
        rethrow(progress.thrown);
        return Found(made.release());
    } catch (const Error &) {
        rethrow(progress.thrown);
        throw;
    }
}

}  // namespace detail

/* Compares a layout, or the netlist of one, with its schematic. A mismatch is no error. */
inline Comparison compare(const Input &layout, const Input &schematic,
                          const LayoutOptions &options = {}) {
    const ohmic_input first = detail::c_input(layout);
    const ohmic_input second = detail::c_input(schematic);
    return detail::look<Comparison, ohmic_comparison>(
        options, [&](const ohmic_layout_options *given, ohmic_comparison **made, ohmic_messages **messages) {
            return ohmic_compare(&first, &second, given, made, messages);
        });
}

/* Finds the circuit of a layout. */
inline Extraction extract(const Input &layout, const LayoutOptions &options = {}) {
    const ohmic_input input = detail::c_input(layout);
    return detail::look<Extraction, ohmic_extraction>(
        options, [&](const ohmic_layout_options *given, ohmic_extraction **made, ohmic_messages **messages) {
            return ohmic_extract(&input, given, made, messages);
        });
}

}  // namespace ohmic

#endif
