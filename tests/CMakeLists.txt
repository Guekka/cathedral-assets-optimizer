find_package(bethutil CONFIG REQUIRED)
find_package(doctest CONFIG REQUIRED)
find_package(fmt CONFIG REQUIRED)
find_package(nlohmann_json CONFIG REQUIRED)
find_package(platform_folders CONFIG REQUIRED)
find_package(
  Qt6
  COMPONENTS Core
  REQUIRED)

add_executable(
  cao_cli_profile_tests
  cli_profile_tests.cpp ../src/main_process.cpp ../src/settings/profile.cpp
  ../src/settings/settings.cpp)
target_include_directories(cao_cli_profile_tests
                           PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../src")
target_compile_features(cao_cli_profile_tests PRIVATE cxx_std_23)
target_link_libraries(
  cao_cli_profile_tests
  PRIVATE btu::bethutil doctest::doctest nlohmann_json::nlohmann_json Qt6::Core
          fmt::fmt sago::platform_folders)

add_test(NAME cao_cli_profile_tests COMMAND cao_cli_profile_tests)
