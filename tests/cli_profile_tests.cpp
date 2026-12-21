#define DOCTEST_CONFIG_IMPLEMENT_WITH_MAIN
#include "manager.hpp"
#include "rust_core_ffi.hpp"
#include "settings/json.hpp"
#include "settings/rust_adapter.hpp"

#include <doctest/doctest.h>

#include <chrono>
#include <filesystem>
#include <fstream>
#include <string>
#include <utility>
#include <vector>

namespace {
class TemporaryFile
{
public:
    TemporaryFile()
    {
        const auto id = std::chrono::steady_clock::now().time_since_epoch().count();
        path_         = std::filesystem::temp_directory_path()
                / ("cao-cli-profile-test-" + std::to_string(id) + ".json");
    }

    ~TemporaryFile()
    {
        std::error_code error;
        std::filesystem::remove(path_, error);
    }

    [[nodiscard]] auto path() const -> const std::filesystem::path & { return path_; }

private:
    std::filesystem::path path_;
};

class TemporaryDirectory
{
public:
    TemporaryDirectory()
    {
        const auto id = std::chrono::steady_clock::now().time_since_epoch().count();
        path_ = std::filesystem::temp_directory_path() / ("cao-rust-manager-test-" + std::to_string(id));
        std::filesystem::create_directories(path_);
    }

    ~TemporaryDirectory()
    {
        std::error_code error;
        std::filesystem::remove_all(path_, error);
    }

    [[nodiscard]] auto path() const -> const std::filesystem::path & { return path_; }

private:
    std::filesystem::path path_;
};

struct GuiEvents
{
    bool cancelled{};
    std::size_t files_counted{};
    std::size_t files_processed{};
};

extern "C" auto test_gui_stop(void *context) noexcept -> std::uint8_t
{
    return static_cast<GuiEvents *>(context)->cancelled ? 1 : 0;
}

extern "C" void test_gui_files_counted(void *context, const std::size_t count) noexcept
{
    static_cast<GuiEvents *>(context)->files_counted = count;
}

extern "C" void test_gui_file_processed(void *context,
                                        CaoCoreNativePath /*path*/,
                                        const std::size_t count) noexcept
{
    static_cast<GuiEvents *>(context)->files_processed += count;
}

struct CliOutput
{
    std::string json;
    bool received{};
};

extern "C" void cli_output(void *context, const CaoCoreSlice bytes) noexcept
{
    if (context == nullptr || (bytes.data == nullptr && bytes.len != 0))
        return;
    try
    {
        auto &output = *static_cast<CliOutput *>(context);
        output.json.assign(reinterpret_cast<const char *>(bytes.data), bytes.len);
        output.received = true;
    }
    catch (...)
    {
    }
}

[[nodiscard]] auto prepare_rust_cli(std::vector<std::string> arguments, void **plan) -> std::uint8_t
{
    auto slices = std::vector<CaoCoreSlice>{};
    slices.reserve(arguments.size());
    for (const auto &argument : arguments)
        slices.push_back({reinterpret_cast<const std::uint8_t *>(argument.data()), argument.size()});
    return cao_core_cli_prepare({slices.data(), slices.size()}, plan);
}

constexpr std::string_view k_empty_profile_config = R"json({
  "optimization_mode": 0,
  "bsa_operation": 0,
  "bsa_make_dummy_plugins": false,
  "bsa_remove_files": false,
  "bsa_allow_compression": false,
  "bsa_make_overrides": false,
  "dry_run": false,
  "target_game": 4,
  "per_file_settings": [{
    "pack": true,
    "pattern": "*",
    "pattern_type": 0,
    "tex_optimize": 0,
    "tex": {"game": 4, "compress": true, "mipmaps": true, "resize_kind": 0,
             "width": 0, "height": 0, "ratio": 0, "min_width": 0, "min_height": 0,
             "landscape_textures": []},
    "nif_optimize": 0,
    "nif": {"target_game": 4, "rename_referenced_textures": true, "optimize": false,
            "headpart_meshes": []},
    "hkx_optimize": 0,
    "hkx_target": 4
  }],
  "bsa": {"version": 4, "max_size": 2097152000, "has_texture_archive": true,
          "suffix": null, "texture_suffix": "Textures", "extension": ".bsa",
          "plugin_extensions": [".esl", ".esm", ".esp"], "dummy_plugin": null,
          "dummy_extension": ".esp", "dummy_plugin_loading_mode": 0,
          "standard_files": [], "texture_files": [], "incompressible_files": []}
})json";
} // namespace

TEST_CASE("Rust manager owns a GUI-level run entrypoint")
{
    TemporaryDirectory directory;
    auto events          = GuiEvents{};
    const auto callbacks = CaoCoreGuiCallbacks{
        .context        = &events,
        .stop_requested = test_gui_stop,
        .files_counted  = test_gui_files_counted,
        .file_processed = test_gui_file_processed,
    };
    const auto &native_path = directory.path().native();
    const auto initialized  = cao_core_run_manager({native_path.data(), native_path.size()},
                                                   {reinterpret_cast<const std::uint8_t *>(
                                                       k_empty_profile_config.data()),
                                                    k_empty_profile_config.size()},
                                                  &callbacks);

    CHECK(initialized == 1);
    CHECK(events.files_counted == 0);
    CHECK(events.files_processed == 0);
}

TEST_CASE("Rust owns CLI argument parsing and reports a typed launch mode")
{
    auto *gui_plan = static_cast<void *>(nullptr);
    CHECK(prepare_rust_cli({"cao", "--json"}, &gui_plan) == 0);
    REQUIRE(gui_plan != nullptr);
    cao_core_cli_drop(gui_plan);

    auto *cli_plan = static_cast<void *>(nullptr);
    CHECK(prepare_rust_cli({"cao", "--cli", "SSE", "mod-a", "mod-b"}, &cli_plan) == 1);
    REQUIRE(cli_plan != nullptr);
    cao_core_cli_drop(cli_plan);

    auto *error_plan = static_cast<void *>(nullptr);
    CHECK(prepare_rust_cli({"cao", "--cli"}, &error_plan) == 2);
    REQUIRE(error_plan != nullptr);
    auto output = CliOutput{};
    CHECK(cao_core_cli_run(error_plan, nullptr, &output, cli_output) == 1);
    REQUIRE(output.received);
    CHECK(nlohmann::json::parse(output.json)["error"] == "Profile name is required when using --cli");
    cao_core_cli_drop(error_plan);
}

TEST_CASE("C++ Manager adapts GUI settings to one Rust manager run")
{
    TemporaryDirectory directory;
    auto settings         = cao::Settings::make_base();
    auto profile          = settings.current_profile();
    profile.input_path    = directory.path();
    profile.bsa_operation = cao::BsaOperation::None;
    settings.replace_current_profile(std::move(profile));

    auto manager = cao::Manager{};
    CHECK_NOTHROW(manager.run_optimization(std::move(settings), std::stop_token{}));
}

TEST_CASE("Rust owns built-in profile and settings defaults")
{
    const auto fnv = cao::Profile::make_base(cao::Game::FNV);
    CHECK_FALSE(fnv.bsa_allow_compression);
    CHECK(fnv.bsa_make_overrides);
    CHECK_FALSE(fnv.per_file_settings().back()->pack);
    CHECK(fnv.per_file_settings().size() == 8);
    CHECK(fnv.per_file_settings()[0]->pattern.text() == u8"textures/landscape/lod/*.dds");
    CHECK(fnv.per_file_settings()[1]->pattern.type() == cao::Pattern::Type::Regex);
    CHECK(std::get<cao::Dimension>(fnv.per_file_settings()[3]->tex.resize)
          == (cao::Dimension{2048, 2048}));

    const auto settings = cao::Settings::make_base();
    const auto profiles = settings.list_profiles();
    REQUIRE(profiles.size() == 5);
    CHECK(profiles[0] == u8"FNV");
    CHECK(profiles[1] == u8"SSE");
    CHECK(profiles[2] == u8"SLE");
    CHECK(profiles[3] == u8"FO4NG");
    CHECK(profiles[4] == u8"Starfield");

    const auto persisted = nlohmann::json(settings).dump();
    const auto normalized
        = cao::settings_detail::rust_profile_json(cao::settings_detail::RustJsonRequest::NormalizeSettings,
                                                  0,
                                                  persisted);
    const auto reloaded = nlohmann::json::parse(normalized).get<cao::Settings>();
    CHECK(reloaded.list_profiles() == profiles);
}

TEST_CASE("Rust owns profile collection mutations behind the Qt settings projection")
{
    auto settings = cao::Settings::make_base();
    auto profile  = settings.get_profile(u8"SSE").value();
    settings.create_profile(u8"GUI Copy", profile);
    CHECK(settings.list_profiles().size() == 6);
    settings.create_profile(u8"GUI Copy", profile);
    CHECK(settings.list_profiles().size() == 6);

    CHECK(settings.set_current_profile(u8"GUI Copy"));
    CHECK(settings.current_profile_name() == u8"GUI Copy");
    CHECK(settings.get_profile(u8"GUI Copy")->target_game == cao::Game::SSE);

    settings.remove(u8"GUI Copy");
    CHECK(settings.list_profiles().size() == 5);
    CHECK(settings.current_profile_name() == u8"FNV");
    CHECK_FALSE(settings.set_current_profile(u8"missing"));
}

TEST_CASE("Rust settings store remains authoritative across Qt projection edits and copies")
{
    auto settings            = cao::Settings::make_base();
    settings.gui.first_run   = false;
    auto profile             = settings.current_profile();
    profile.dry_run          = true;
    profile.bsa_remove_files = false;
    CHECK_FALSE(nlohmann::json(profile).contains("bsa_remove_files"));
    settings.replace_current_profile(profile);
    CHECK_FALSE(settings.gui.first_run);

    const auto runtime_profile = nlohmann::json::parse(settings.current_profile_json());
    CHECK(runtime_profile["dry_run"] == true);
    CHECK(runtime_profile["bsa_remove_files"] == false);

    auto copy                       = settings;
    auto copied_profile             = copy.current_profile();
    copied_profile.dry_run          = false;
    copied_profile.bsa_remove_files = true;
    copy.replace_current_profile(std::move(copied_profile));

    CHECK(settings.current_profile().dry_run);
    CHECK_FALSE(copy.current_profile().dry_run);
    CHECK_FALSE(settings.current_profile().bsa_remove_files);
    CHECK(copy.current_profile().bsa_remove_files);

    auto assigned            = cao::Settings::make_base();
    assigned                 = settings;
    auto assigned_profile    = assigned.current_profile();
    assigned_profile.dry_run = false;
    assigned.replace_current_profile(std::move(assigned_profile));
    CHECK(settings.current_profile().dry_run);
    CHECK_FALSE(assigned.current_profile().dry_run);
    auto moved = std::move(assigned);
    CHECK_FALSE(moved.current_profile().dry_run);
}

TEST_CASE("Rust owns per-file pattern list mutations behind the Qt projection")
{
    auto settings = cao::Settings::make_base();
    REQUIRE(settings.set_current_profile(u8"SSE"));
    const auto base = *settings.current_profile().per_file_settings().back();

    auto first     = base;
    first.pattern  = cao::Pattern{u8"first/*.dds"};
    auto second    = base;
    second.pattern = cao::Pattern{u8"second/*.dds"};
    settings.prepend_current_per_file_settings(first);
    settings.prepend_current_per_file_settings(second);

    auto rules = settings.current_profile().per_file_settings();
    REQUIRE(rules.size() == 3);
    CHECK(rules[0]->pattern.text() == u8"second/*.dds");
    REQUIRE(settings.move_current_per_file_settings(0, 2));
    rules = settings.current_profile().per_file_settings();
    CHECK(rules[0]->pattern.text() == u8"first/*.dds");
    auto edited = *rules[0];
    edited.pack = false;
    CHECK(settings.replace_current_per_file_settings(edited.pattern.text(), edited));
    CHECK_FALSE(settings.current_profile().per_file_settings()[0]->pack);
    CHECK(settings.rename_current_per_file_settings(u8"first/*.dds", u8"renamed/*.dds"));
    CHECK(settings.current_profile().per_file_settings()[0]->pattern.text() == u8"renamed/*.dds");
    CHECK(settings.remove_current_per_file_settings(u8"renamed/*.dds"));
    rules = settings.current_profile().per_file_settings();
    REQUIRE(rules.size() == 2);
    CHECK(rules[0]->pattern.text() == u8"second/*.dds");
}

TEST_CASE("JSON profile loading preserves profile values")
{
    TemporaryFile json_file;

    cao::Profile expected;
    expected.dry_run           = true;
    expected.gpu_index         = 3;
    expected.optimization_mode = cao::OptimizationMode::SeveralMods;
    expected.target_game       = cao::Game::FNV;
    expected.input_path        = std::filesystem::path("saved-mods");

    const auto exported
        = cao::settings_detail::rust_profile_json(cao::settings_detail::RustJsonRequest::NormalizeProfile,
                                                  0,
                                                  nlohmann::json(expected).dump());
    REQUIRE(cao::json::save_to_file(nlohmann::json::parse(exported), json_file.path()));

    const auto request = nlohmann::json{{"path", json_file.path()}}.dump();
    const auto normalized
        = cao::settings_detail::rust_profile_json(cao::settings_detail::RustJsonRequest::LoadProfileFile,
                                                  0,
                                                  request);
    const auto loaded = nlohmann::json::parse(normalized).get<cao::Profile>();
    CHECK(loaded.dry_run == expected.dry_run);
    CHECK(loaded.gpu_index == expected.gpu_index);
    CHECK(loaded.optimization_mode == expected.optimization_mode);
    CHECK(loaded.target_game == expected.target_game);
    CHECK(loaded.input_path == expected.input_path);
}

TEST_CASE("JSON profile loading rejects missing and invalid files")
{
    const auto load_profile = [](const std::filesystem::path &path) {
        const auto request = nlohmann::json{{"path", path}}.dump();
        return cao::settings_detail::rust_profile_json(cao::settings_detail::RustJsonRequest::LoadProfileFile,
                                                       0,
                                                       request);
    };
    TemporaryFile missing_file;
    CHECK_THROWS_AS(static_cast<void>(load_profile(missing_file.path())), std::runtime_error);

    TemporaryFile invalid_file;
    {
        std::ofstream stream(invalid_file.path());
        REQUIRE(stream.good());
        stream << "{";
    }
    CHECK_THROWS_AS(static_cast<void>(load_profile(invalid_file.path())), std::runtime_error);
}

TEST_CASE("per-mod profiles are isolated copies with single-mod mode")
{
    cao::Profile source;
    source.dry_run           = true;
    source.bsa_remove_files  = false;
    source.input_path        = std::filesystem::path("original-mods");
    source.optimization_mode = cao::OptimizationMode::SeveralMods;

    const auto first_path      = std::filesystem::path("first-mod");
    const auto second_path     = std::filesystem::path("second-mod");
    const auto profile_for_mod = [&source](const std::filesystem::path &path) {
        auto profile_json                = nlohmann::json(source);
        profile_json["bsa_remove_files"] = source.bsa_remove_files;
        const auto request = nlohmann::json{{"profile", std::move(profile_json)}, {"path", path}}.dump();
        const auto result
            = cao::settings_detail::rust_profile_json(cao::settings_detail::RustJsonRequest::ProfileForModPath,
                                                      0,
                                                      request);
        return nlohmann::json::parse(result).get<cao::Profile>();
    };
    const auto first  = profile_for_mod(first_path);
    const auto second = profile_for_mod(second_path);

    CHECK(first.input_path == first_path);
    CHECK(first.optimization_mode == cao::OptimizationMode::SingleMod);
    CHECK(first.dry_run == source.dry_run);
    CHECK_FALSE(first.bsa_remove_files);

    CHECK(second.input_path == second_path);
    CHECK(second.optimization_mode == cao::OptimizationMode::SingleMod);

    CHECK(source.input_path == std::filesystem::path("original-mods"));
    CHECK(source.optimization_mode == cao::OptimizationMode::SeveralMods);
}

TEST_CASE("per-mod profile rejects an empty path")
{
    const cao::Profile source;
    auto profile_json                = nlohmann::json(source);
    profile_json["bsa_remove_files"] = source.bsa_remove_files;
    const auto request = nlohmann::json{{"profile", std::move(profile_json)}, {"path", ""}}.dump();
    CHECK_THROWS_AS(static_cast<void>(cao::settings_detail::rust_profile_json(
                        cao::settings_detail::RustJsonRequest::ProfileForModPath, 0, request)),
                    std::runtime_error);
}
