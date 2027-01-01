// The power in a load, for many loads at once, and a filter with complex results.
#include <algorithm>
#include <cmath>
#include <complex>
#include <iomanip>
#include <iostream>
#include <span>
#include <vector>

#include "ohmic.hpp"

int main() {
    const auto circuit = ohmic::Circuit::from_text(R"(Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
)");

    std::vector<double> loads;
    for (int load = 10; load <= 100; load += 10) {
        loads.push_back(load);
    }
    const auto results = circuit.sweep({{"load", loads}, {"supply", {5, 10}}});
    std::size_t best = 0;
    double most = 0;
    for (std::size_t point = 0; point < results.size(); ++point) {
        const double power = results.analysis("op", point).measurement("power");
        if (power > most) {
            most = power;
            best = point;
        }
    }
    std::cout << results.size() << " points, most power " << most << " W at";
    for (const auto &[name, value] : results.values(best)) {
        std::cout << ' ' << name << '=' << value;
    }
    std::cout << '\n';

    const auto filter = ohmic::Circuit::from_text(R"(A filter with a cutoff near 159 Hz
V1 in  0   ac 1
R1 in  out 1k
C1 out 0   1u
)");
    const auto response = filter.run(".ac dec 100 1 100k");
    const auto ac = response.analysis("ac");
    const auto frequency = ac.scale();
    const std::span<const std::complex<double>> output = ac.complex("v(out)");
    const auto below = std::ranges::find_if(
        output, [](std::complex<double> value) { return std::abs(value) < std::sqrt(0.5); });
    const auto cutoff = static_cast<std::size_t>(below - output.begin());
    std::cout << std::fixed << std::setprecision(1) << "3 dB below at " << frequency[cutoff]
              << " Hz, " << ac.real("vdb(out)").back() << " dB at the end\n";
}
