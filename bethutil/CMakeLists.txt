cmake_minimum_required(VERSION 3.19)

set(BETHUTIL_RUST_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../rust/bethutil")
set(BETHUTIL_RUST_TARGET_DIR "${CMAKE_BINARY_DIR}/rust-target")

include(CTest)
if(BUILD_TESTING)
  add_subdirectory(tests)
endif()
