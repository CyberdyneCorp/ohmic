// A second file with the same header, included twice: nothing may be defined twice.
#include "ohmic.h"
#include "ohmic.hpp"
#include "ohmic.hpp"

std::string version_from_elsewhere();
std::string version_from_elsewhere() { return ohmic::version(); }
