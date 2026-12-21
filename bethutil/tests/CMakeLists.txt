macro(acquire_test NAME)
  file(ARCHIVE_EXTRACT
       INPUT "${CMAKE_CURRENT_SOURCE_DIR}/../data/${NAME}.7z"
       DESTINATION "${CMAKE_CURRENT_BINARY_DIR}/${NAME}")
endmacro()

acquire_test("bsa_clean_dummy_plugins")
acquire_test("bsa_unpack")
acquire_test("bsa_load_save")
acquire_test("convert-hkx")
acquire_test("decompress")
acquire_test("esp")
acquire_test("make_transparent_alpha")
acquire_test("modfolder_transform")
acquire_test("modfolder_ignore_existing")
acquire_test("optimize")
acquire_test("nif_optimize")
acquire_test("resize")
acquire_test("convert")
acquire_test("convert_bc1")
acquire_test("exe")
acquire_test("mod_manager")
acquire_test("nif_convert")
acquire_test("pack")
acquire_test("convert2")
acquire_test("generate_mipmaps")
acquire_test("modfolder")
acquire_test("nif_corrupted")
acquire_test("read_file")
acquire_test("nif_memory_io")
acquire_test("tex_memory_io")
acquire_test("crunch_resize")
acquire_test("crunch_mipmaps")
acquire_test("crunch_compress_dxt1")
acquire_test("crunch_compress_dxt5")

find_program(CARGO_EXECUTABLE cargo REQUIRED)
add_test(
  NAME bethutil_rust_tests
  COMMAND "${CARGO_EXECUTABLE}" test --locked --offline --manifest-path
          "${BETHUTIL_RUST_DIR}/Cargo.toml")
set_tests_properties(
  bethutil_rust_tests
  PROPERTIES
    WORKING_DIRECTORY "${BETHUTIL_RUST_DIR}"
    ENVIRONMENT
      "BETHUTIL_TEX_TEST_DATA_DIR=${CMAKE_CURRENT_BINARY_DIR};BETHUTIL_BSA_TEST_DATA_DIR=${CMAKE_CURRENT_BINARY_DIR};CARGO_TARGET_DIR=${BETHUTIL_RUST_TARGET_DIR}"
)
