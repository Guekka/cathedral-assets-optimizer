find_program(CARGO_EXECUTABLE cargo REQUIRED)

add_test(
  NAME cao_rust_tests
  COMMAND "${CARGO_EXECUTABLE}" test --package cao_core --locked)
set_tests_properties(
  cao_rust_tests
  PROPERTIES
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    ENVIRONMENT
      "CARGO_TARGET_DIR=${RUST_WORKSPACE_TARGET_DIR};BETHUTIL_BSA_TEST_DATA_DIR=${CMAKE_BINARY_DIR}/bethutil/tests;BETHUTIL_TEX_TEST_DATA_DIR=${CMAKE_BINARY_DIR}/bethutil/tests"
)
