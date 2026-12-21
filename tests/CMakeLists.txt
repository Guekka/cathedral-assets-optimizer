find_package(doctest CONFIG REQUIRED)
find_package(nlohmann_json CONFIG REQUIRED)
find_package(
  Qt6
  COMPONENTS Core
  REQUIRED)
set(CMAKE_AUTOMOC ON)

add_executable(
  cao_cli_profile_tests
  cli_profile_tests.cpp ../src/manager.cpp ../src/manager.hpp
  ../src/settings/profile.cpp ../src/settings/settings.cpp
  ../src/settings/rust_adapter.cpp)
target_include_directories(cao_cli_profile_tests
                           PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../src")
target_compile_features(cao_cli_profile_tests PRIVATE cxx_std_23)
target_link_libraries(
  cao_cli_profile_tests
  PRIVATE cao_rust_backend doctest::doctest nlohmann_json::nlohmann_json Qt6::Core
)
add_dependencies(cao_cli_profile_tests cao_rust_core_build)

add_test(NAME cao_cli_profile_tests COMMAND cao_cli_profile_tests)

find_program(CARGO_EXECUTABLE cargo REQUIRED)
add_test(
  NAME cao_rust_tests
  COMMAND "${CARGO_EXECUTABLE}" test --package cao_core --locked --offline)
set_tests_properties(
  cao_rust_tests
  PROPERTIES
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    ENVIRONMENT
      "CARGO_TARGET_DIR=${RUST_WORKSPACE_TARGET_DIR};BETHUTIL_BSA_TEST_DATA_DIR=${CMAKE_BINARY_DIR}/bethutil/tests;BETHUTIL_TEX_TEST_DATA_DIR=${CMAKE_BINARY_DIR}/bethutil/tests"
)
