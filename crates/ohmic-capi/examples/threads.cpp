// Two circuits on two threads, and a third that another thread stops.
#include <chrono>
#include <exception>
#include <iostream>
#include <string>
#include <thread>

#include "ohmic.hpp"

namespace {

// The voltage of a capacitor after 1 ms.
double charged(double resistance) {
    auto circuit = ohmic::Circuit::from_text(R"(A capacitor charges
.param r=1k
V1 in  0   5
R1 in  out {r}
C1 out 0   1u ic=0
.tran 1u 1m uic
)",
                                             {.parameters = {{"r", resistance}}});
    const auto results = circuit.run();
    return results.analysis("tran").real("v(out)").back();
}

// Ten seconds in steps of a nanosecond would take very long.
void endless(const ohmic::Stop &stop) {
    const auto circuit = ohmic::Circuit::from_text(R"(Endless
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
)");
    try {
        circuit.run("", {.stop = &stop});
        std::cout << "it has an end\n";
    } catch (const ohmic::Error &error) {
        const bool is_stopped = error.status() == ohmic::Status::stopped;
        // There are no results if the stop came before the analysis began.
        const bool has_rows =
            error.results() && !error.results()->analysis("tran").scale().empty();
        std::cout << (is_stopped ? "stopped" : error.what()) << (has_rows ? " with" : " without")
                  << " rows\n";
    }
}

}  // namespace

int main() {
    double first = 0;
    double second = 0;
    std::thread one([&] { first = charged(1e3); });
    std::thread two([&] { second = charged(2e3); });
    one.join();
    two.join();
    std::cout.precision(3);
    std::cout << first << " V and " << second << " V\n";

    const ohmic::Stop stop;
    std::thread simulation([&] { endless(stop); });
    std::this_thread::sleep_for(std::chrono::milliseconds(200));
    stop.request();
    simulation.join();

    try {
        ohmic::Circuit::from_text("Endless\nV1 a 0 sin(0 1 1meg)\nR1 a 0 1k\n")
            .run(".tran 1n 10", {.progress = [](double) { throw std::string("enough"); }});
    } catch (const std::string &reason) {
        std::cout << "the progress function said: " << reason << '\n';
    }
}
