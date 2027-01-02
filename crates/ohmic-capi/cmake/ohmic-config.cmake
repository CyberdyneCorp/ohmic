# Finds what `cargo build --release -p ohmic-capi` made in a copy of the repository:
#
#   find_package(ohmic 0.6 CONFIG REQUIRED PATHS /path/to/ohmic/crates/ohmic-capi/cmake)
#   target_link_libraries(program PRIVATE ohmic::ohmic)
#
# ohmic::ohmic is the shared library and ohmic::static the static one. If they are not in
# target/release, set OHMIC_LIBRARY_DIR to their folder, such as target/aarch64-apple-ios/release.

get_filename_component(_ohmic_root "${CMAKE_CURRENT_LIST_DIR}/.." ABSOLUTE)
get_filename_component(_ohmic_built "${_ohmic_root}/../../target/release" ABSOLUTE)
set(OHMIC_LIBRARY_DIR "${_ohmic_built}" CACHE PATH "Folder with the libraries of Ohmic")

set(_ohmic_shared
    "${OHMIC_LIBRARY_DIR}/${CMAKE_SHARED_LIBRARY_PREFIX}ohmic_capi${CMAKE_SHARED_LIBRARY_SUFFIX}")
set(_ohmic_static
    "${OHMIC_LIBRARY_DIR}/${CMAKE_STATIC_LIBRARY_PREFIX}ohmic_capi${CMAKE_STATIC_LIBRARY_SUFFIX}")

if(EXISTS "${_ohmic_shared}" AND NOT TARGET ohmic::ohmic)
  add_library(ohmic::ohmic SHARED IMPORTED)
  # Without IMPORTED_NO_SONAME, programs would look for the library at its present place only.
  set_target_properties(
    ohmic::ohmic
    PROPERTIES IMPORTED_LOCATION "${_ohmic_shared}"
               IMPORTED_NO_SONAME TRUE
               IMPORTED_IMPLIB "${_ohmic_shared}.lib"
               INTERFACE_INCLUDE_DIRECTORIES "${_ohmic_root}/include")
endif()

if(EXISTS "${_ohmic_static}" AND NOT TARGET ohmic::static)
  add_library(ohmic::static STATIC IMPORTED)
  set_target_properties(
    ohmic::static PROPERTIES IMPORTED_LOCATION "${_ohmic_static}" INTERFACE_INCLUDE_DIRECTORIES
                                                                  "${_ohmic_root}/include")
  if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    # `cargo rustc -p ohmic-capi --crate-type staticlib -- --print native-static-libs` lists them.
    set_target_properties(ohmic::static PROPERTIES INTERFACE_LINK_LIBRARIES
                                                   "gcc_s;util;rt;pthread;m;dl")
  endif()
  # For macOS, iOS and its simulator that lists only System, c and m, which every program has there.
endif()

if(NOT TARGET ohmic::ohmic AND NOT TARGET ohmic::static)
  set(ohmic_FOUND FALSE)
  set(ohmic_NOT_FOUND_MESSAGE
      "There is no library in ${OHMIC_LIBRARY_DIR}. Run `cargo build --release -p ohmic-capi`, or set OHMIC_LIBRARY_DIR."
  )
endif()

unset(_ohmic_root)
unset(_ohmic_built)
unset(_ohmic_shared)
unset(_ohmic_static)
