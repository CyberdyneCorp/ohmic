// What ohmic.hpp promises beyond ohmic.h. tests/programs.rs compiles and runs it.
#include <cmath>
#include <cstdlib>
#include <iostream>
#include <string>
#include <stdexcept>
#include <type_traits>
#include <utility>

#include "ohmic.hpp"

// Another file of the program that includes the same header.
std::string version_from_elsewhere();

namespace {

using ohmic::Circuit;
using ohmic::Error;
using ohmic::Status;

void expect(bool holds, const char *text, int line) {
    if (!holds) {
        std::cerr << "line " << line << ": " << text << '\n';
        std::exit(1);
    }
}
#define EXPECT(...) expect((__VA_ARGS__), #__VA_ARGS__, __LINE__)

// The error that a function throws.
template <typename Function>
Error thrown(Function function) {
    try {
        function();
    } catch (const Error &error) {
        return error;
    }
    return Error(Status::ok, "nothing was thrown");
}

template <typename T>
constexpr bool is_owner = std::is_nothrow_move_constructible_v<T> &&
                          std::is_nothrow_move_assignable_v<T> && !std::is_copy_constructible_v<T> &&
                          !std::is_copy_assignable_v<T>;
static_assert(is_owner<Circuit> && is_owner<ohmic::Results> && is_owner<ohmic::Live>);
static_assert(is_owner<ohmic::Stop> && is_owner<ohmic::Specification>);
static_assert(is_owner<ohmic::Verification> && is_owner<ohmic::Ranking>);
static_assert(is_owner<ohmic::FaultReport>);
static_assert(is_owner<ohmic::Comparison> && is_owner<ohmic::Extraction>);

const char *const FILTER = R"(A filter
.param r=1k
V1 in  0   dc 0 ac 1 pulse(0 5 0 1u 1u 1m 2m)
R1 in  out {r}
C1 out 0   1u
.tran 10u 8m
.ac dec 5 1 10k
.meas tran half when v(out)=2.5
.meas tran never when v(out)=9
.four 500 v(out)
)";

void circuits() {
    const auto circuit = Circuit::from_text(FILTER, {.parameters = {{"r", 2e3}}});
    EXPECT(circuit.title() == "A filter" && circuit.dialect() == "ngspice");
    EXPECT(circuit.analyses() == std::vector<std::string>{"tran", "ac"});
    EXPECT(circuit.messages().empty());
    EXPECT(circuit.parameters() == ohmic::Values{{"r", 2e3}, {"temper", 27}});
    EXPECT(circuit.with_values({{"r", 5}}).parameters()[0].second == 5);
    EXPECT(circuit.with_analyses(".op").analyses() == std::vector<std::string>{"op"});
    EXPECT(Circuit::from_text("Nothing\nR1 a 0 1\n").analyses().empty());
}

void results() {
    const auto results = Circuit::from_text(FILTER).run();
    EXPECT(results.size() == 1 && results.values(0).empty());
    EXPECT(results.point_name(0).empty() && results.point_error(0).empty());
    EXPECT(results.messages().size() == 1);
    EXPECT(results.messages()[0].about == ohmic::About::result);
    EXPECT(results.analyses().size() == 2);

    const auto tran = results.analysis("tran");
    EXPECT(tran.name() == "tran" && tran.error().empty() && tran.output().empty());
    const auto table = tran.table("tran");
    EXPECT(table.name() == "tran" && table.is_complete() && !table.is_complex() && table.has_scale());
    EXPECT(table.signals() == std::vector<std::string>{"time", "v(in)", "i(v1)", "v(out)"});
    EXPECT(table.unit("v(out)") == "V" && table.rows() == tran.scale().size());
    // The same memory, not a copy.
    EXPECT(tran.real("v(out)").data() == tran.table_with("v(out)").real("V(OUT)").data());
    EXPECT(tran.tables().size() == 1);

    const auto measured = tran.measurements();
    EXPECT(measured.size() == 2 && measured[0].first == "half" && std::isnan(measured[1].second));
    EXPECT(tran.measurement("half") == measured[0].second);
    const auto harmonics = tran.fourier();
    EXPECT(harmonics.size() == 1 && harmonics[0].signal == "v(out)" && harmonics[0].frequency == 500);
    EXPECT(harmonics[0].frequencies[1] == 1000 && harmonics[0].magnitudes.size() == 9);
    EXPECT(harmonics[0].phases.size() == 9 && harmonics[0].distortion > 0);
    EXPECT(results.analysis("ac").fourier().empty());

    const auto ac = results.analysis("ac").tables().at(0);
    const auto output = ac.complex("v(out)");
    EXPECT(ac.is_complex() && output.size() == ac.rows());
    EXPECT(std::abs(std::abs(output[0]) - ac.real("vm(out)")[0]) < 1e-15);
    EXPECT(output.back().imag() < 0);

    const auto op = Circuit::from_text(FILTER).run("op");
    EXPECT(op.analysis("op").value("v(out)") == 0);
}

void errors() {
    const auto mistake = thrown([] {
        Circuit::from_text("Mistake\nR1 a 0 1k5\n", {.path = "wrong.cir"});
    });
    EXPECT(mistake.status() == Status::netlist && !mistake.results());
    EXPECT(!mistake.messages().empty() && mistake.messages()[0].path == "wrong.cir");
    EXPECT(mistake.messages()[0].line == 2 && mistake.messages()[0].code == "E0202");
    EXPECT(mistake.messages()[0].severity == ohmic::Severity::error);
    EXPECT(std::string(mistake.what()).find("1k5") != std::string::npos);

    EXPECT(thrown([] { Circuit::from_file("nowhere.cir"); }).status() == Status::file);
    // The end would be lost without a word.
    const std::string cut("Cut\nR1 a 0 1\n\0R2 a 0 1\n", 23);
    EXPECT(thrown([&] { Circuit::from_text(cut); }).status() == Status::argument);

    const auto conflict = Circuit::from_text("Conflict\nV1 a 0 1\nV2 a 0 2\n.op\n.tran 1u 1m\n");
    const auto failed = thrown([&] { conflict.run(); });
    EXPECT(failed.status() == Status::simulation && failed.results());
    EXPECT(!failed.results()->analysis("op").error().empty());

    auto circuit = Circuit::from_text(FILTER);
    const auto results = circuit.run();
    const auto tran = results.analysis("tran");
    EXPECT(thrown([&] { results.analysis("dc"); }).status() == Status::not_found);
    EXPECT(thrown([&] { results.analysis("tran", 1); }).status() == Status::argument);
    EXPECT(thrown([&] { results.analyses(1); }).status() == Status::argument);
    EXPECT(thrown([&] { results.values(1); }).status() == Status::argument);
    EXPECT(thrown([&] { tran.real("v(q)"); }).status() == Status::not_found);
    EXPECT(thrown([&] { tran.complex("v(out)"); }).status() == Status::argument);
    EXPECT(thrown([&] { tran.value("v(out)"); }).status() == Status::argument);
    EXPECT(thrown([&] { tran.measurement("never"); }).status() == Status::not_found);
    EXPECT(thrown([&] { circuit.sweep_points({{"r"}, {}}); }).status() == Status::argument);
    EXPECT(thrown([&] { circuit.sweep_points({{"r", "s"}, {1}}); }).status() == Status::argument);
    EXPECT(thrown([] { ohmic::parse_number("much"); }).status() == Status::argument);
    EXPECT(ohmic::parse_number("4.7k") == 4700);
    ohmic::limit_threads(2);
    EXPECT(ohmic::status_name(Status::not_found) == "not found");

    // One that was moved from throws, also where C gives 0.
    const Circuit moved = std::move(circuit);
    EXPECT(moved.title() == "A filter");
    EXPECT(thrown([&] { circuit.title(); }).status() == Status::argument);
    EXPECT(thrown([&] { circuit.analyses(); }).status() == Status::argument);
    EXPECT(thrown([&] { circuit.run(); }).status() == Status::argument);
    circuit = Circuit::from_text("Another\nR1 a 0 1\n");
    EXPECT(circuit.title() == "Another");
}

void sweeps() {
    const auto circuit = Circuit::from_text("Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n");
    double done = 0;
    ohmic::RunOptions options{.signals = {"i(v1)"}, .jobs = 2, .progress = [&](double part) {
                                  done = part;
                              }};
    const auto results = circuit.sweep_points({{"r"}, {1, 2, 5}}, "op", options);
    EXPECT(results.size() == 3 && done == 1);
    EXPECT(results.values(2) == ohmic::Values{{"r", 5}});
    EXPECT(results.analysis("op", 2).value("i(v1)") == -1);
    EXPECT(results.analysis("op").table("op").signals().size() == 1);
}

void live() {
    const auto circuit = Circuit::from_text("Pin\nVpin a 0 external rser=1k\nC1 a 0 1u ic=0\n");
    auto live = circuit.live(".tran 10u 2m");
    EXPECT(live.start().analyses()[0].scale().size() == 1);
    live.drive("vpin", {{0, 0}, {1e-6, 5}});
    const ohmic::Stop stop;
    const auto slice = live.go_on(1e-3, &stop);
    EXPECT(live.time() == 1e-3 && !live.has_ended());
    EXPECT(slice.analyses()[0].real("v(a)").back() == live.value("v(a)"));
    live.set_resistance("vpin", INFINITY);
    live.go_on(5e-3);
    EXPECT(live.has_ended());
    EXPECT(thrown([&] { live.go_on(6e-3); }).status() == Status::argument);

    auto other = circuit.live(".tran 10u 2m");
    stop.request();
    EXPECT(thrown([&] { other.go_on(1e-3, &stop); }).status() == Status::stopped);
}

}  // namespace

void rows() {
    const auto circuit = Circuit::from_text(FILTER);
    std::size_t rows = 0;
    std::string name;
    ohmic::RowsOptions options;
    options.function = [&](const ohmic_rows &news) {
        rows += news.count;
        name = news.name;
        return true;
    };
    const auto results = circuit.run_rows(options, "tran");
    EXPECT(name == "tran" && rows == results.analysis("tran").scale().size());

    // An exception does not go through the library, and comes out here.
    options.function = [](const ohmic_rows &) -> bool { throw std::runtime_error("mine"); };
    std::string caught;
    try {
        circuit.run_rows(options);
    } catch (const std::runtime_error &error) {
        caught = error.what();
    }
    EXPECT(caught == "mine");

    options.function = [](const ohmic_rows &news) { return news.count == 0; };
    const auto stopped = thrown([&] { circuit.run_rows(options, ".tran 1u 10"); });
    EXPECT(stopped.status() == Status::stopped && stopped.results());
    EXPECT(!stopped.results()->analysis("tran").scale().empty());
    options.function = nullptr;
    options.raw_path = "/nowhere/rows.raw";
    EXPECT(thrown([&] { circuit.run_rows(options); }).status() == Status::file);
}

const char *const INVERTER = R"(An inverter
.subckt inverter a y vdd vss
Xn y a vss vss nfet w=0.65 l=0.15
Xp y a vdd vdd pfet w=2 l=0.15
.ends
)";

void layouts() {
    const std::string text = INVERTER;
    std::string wide = text;
    wide.replace(wide.find("w=2"), 3, "w=3");
    double done = 0;
    ohmic::LayoutOptions options;
    options.rules_text = ".device nfet pfet kind=transistor\n";
    options.progress = [&](double part) { done = part; };
    const auto same = ohmic::compare({.data = text}, {.data = text}, options);
    EXPECT(same->verdict == OHMIC_MATCH && done == 1 && same->extraction == nullptr);
    auto other = ohmic::compare({.path = "wide", .data = wide}, {.data = text}, options);
    EXPECT(other->verdict == OHMIC_MISMATCH);
    // The struct stays at its place.
    const auto moved = std::move(other);
    const auto sizes = ohmic::list(moved->sizes, moved->size_count);
    EXPECT(sizes.size() == 1 && std::string(sizes[0]->size) == "w");
    EXPECT(std::string(moved->json).find("\"layout\":\"wide\"") != std::string::npos);
    EXPECT(moved.messages().size() == moved->warning_count);

    // A library that is not there is an error, so the names reach the library for C.
    options.libraries = {"nowhere.spice"};
    EXPECT(thrown([&] { ohmic::compare({.data = text}, {.data = text}, options); }).status() != Status::ok);
    options.libraries.clear();
    options.black_boxes = {"nowhere"};
    EXPECT(thrown([&] { ohmic::compare({.data = text}, {.data = text}, options); }).status() != Status::ok);
    options.black_boxes.clear();
    options.rules_text += ".device box kind=cell\n";
    const std::string boxes = "Boxes\n.subckt top a b\nX1 a b box\n.ends\n";
    const auto gaps = ohmic::compare({.data = boxes}, {.data = boxes}, options);
    EXPECT(gaps->not_checked_count == 1);
    EXPECT(std::string(gaps->not_checked[0]) == "the inside of `box`");

    options.rules_text = "nonsense\n";
    const auto wrong = thrown([&] { ohmic::compare({.data = text}, {.data = text}, options); });
    EXPECT(wrong.status() == Status::netlist && !wrong.messages().empty());
    EXPECT(wrong.messages()[0].about == ohmic::About::rules && !wrong.messages()[0].position);
    EXPECT(thrown([] { ohmic::extract({.path = "nowhere.gds"}); }).status() == Status::file);
    options.progress = [](double) { throw std::runtime_error("mine"); };
    std::string caught;
    try {
        ohmic::compare({.data = text}, {.data = text}, options);
    } catch (const std::runtime_error &error) {
        caught = error.what();
    }
    EXPECT(caught == "mine");
}

void specifications() {
    EXPECT(thrown([] { ohmic::Specification::from_file("nowhere.spec"); }).status() == Status::file);
    const auto wrong = thrown([] { ohmic::Specification::from_text(".limit\n"); });
    EXPECT(wrong.status() == Status::netlist && !wrong.messages().empty());
}

// With the path of a specification.
void specification(const char *path) {
    const auto asked = ohmic::Specification::from_file(path, {.parameters = {{"r2", 1.01e3}}});
    EXPECT(std::string(asked->title) == "Divider" && asked->limit_count == 1);
    const auto found = asked.verify({.jobs = 1});
    EXPECT(found->verdict == OHMIC_PASS && found->interrupted == 0 && found.messages().empty());
    EXPECT(found->limits[0]->worst->condition == 1);
    EXPECT(asked.verify({}, 1)->points == 1);
    EXPECT(asked.optimize({}, 20)->optimum->passed == 1);
    EXPECT(asked.rank({}, true)->measurement_count == 1);
    EXPECT(asked.faults()->fault_count > 0);
}

int main(int count, char **arguments) {
    rows();
    layouts();
    specifications();
    if (count > 1) {
        specification(arguments[1]);
    }
    circuits();
    results();
    errors();
    sweeps();
    live();
    EXPECT(ohmic::version() == OHMIC_VERSION && version_from_elsewhere() == OHMIC_VERSION);
    std::cout << "all good\n";
}
