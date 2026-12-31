# The programs beside this folder, built with CMake. In a copy of the repository:
#
#   cargo build --release -p ohmic-capi
#   cmake -S crates/ohmic-capi/examples/cmake -B build
#   cmake --build build
#   build/rc_filter
cmake_minimum_required(VERSION 3.16)
project(ohmic_examples LANGUAGES C CXX)

find_package(ohmic 0.3 CONFIG REQUIRED PATHS "${CMAKE_CURRENT_LIST_DIR}/../../cmake" NO_DEFAULT_PATH)
find_package(Threads REQUIRED)

add_executable(rc_filter ../rc_filter.c)
target_compile_features(rc_filter PRIVATE c_std_99)
target_link_libraries(rc_filter PRIVATE ohmic::ohmic)
if(UNIX)
  target_link_libraries(rc_filter PRIVATE m)
endif()

add_executable(sweep ../sweep.cpp)
target_compile_features(sweep PRIVATE cxx_std_20)
target_link_libraries(sweep PRIVATE ohmic::ohmic)

# A program that needs no library of Ohmic when it runs.
add_executable(threads_static ../threads.cpp)
target_compile_features(threads_static PRIVATE cxx_std_20)
target_link_libraries(threads_static PRIVATE ohmic::static Threads::Threads)
