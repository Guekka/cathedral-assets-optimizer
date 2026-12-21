cmake_minimum_required(VERSION 3.18)
include_guard(GLOBAL)

project(
  Cathedral_Assets_Optimizer
  VERSION 7.0.0
  LANGUAGES CXX)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

include(cmake/BuildType.cmake)

set(RUST_WORKSPACE_TARGET_DIR "${CMAKE_BINARY_DIR}/rust-target")
add_subdirectory(bethutil)
add_subdirectory(src)

if(CMAKE_PROJECT_NAME STREQUAL PROJECT_NAME AND BUILD_TESTING)
  enable_testing()
  add_subdirectory(tests)
endif()
