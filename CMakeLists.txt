cmake_minimum_required(VERSION 3.21)
project(Cathedral_Assets_Optimizer VERSION 7.0.0 LANGUAGES NONE)

include(CTest)
set(RUST_WORKSPACE_TARGET_DIR "${CMAKE_BINARY_DIR}/rust-target")
add_subdirectory(bethutil)
if(BUILD_TESTING)
  add_subdirectory(tests)
endif()
