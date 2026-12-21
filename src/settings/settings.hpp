/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
#pragma once

#include "profile.hpp"

#include <nlohmann/json.hpp>

namespace cao {
struct GuiSettings
{
    GuiTheme gui_theme     = GuiTheme::Dark;
    bool remember_gui_mode = false;
    GuiMode gui_mode       = GuiMode::QuickOptimize;

    bool first_run = true;

    std::u8string selected_pattern = k_default_pattern.text();
};

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(
    GuiSettings, gui_theme, remember_gui_mode, gui_mode, first_run, selected_pattern)

/// Qt-facing snapshot of the Rust SettingsStore; mutations and persistence are delegated through
/// the settings adapter.
class Settings
{
public:
    Settings() = default;
    ~Settings();
    Settings(const Settings &other);
    Settings(Settings &&other) noexcept;
    auto operator=(const Settings &other) -> Settings &;
    auto operator=(Settings &&other) noexcept -> Settings &;

    void create_profile(std::u8string profile_name, Profile base_profile);

    [[nodiscard]] auto current_profile() const noexcept -> const Profile &;
    void replace_current_profile(Profile profile);

    [[nodiscard]] auto current_profile_name() const noexcept -> std::u8string_view;

    [[nodiscard]] auto set_current_profile(std::u8string_view profile) -> bool;
    [[nodiscard]] auto get_profile(std::u8string_view profile_name) const -> std::optional<Profile>;

    [[nodiscard]] auto list_profiles() const -> std::vector<std::u8string>;

    void remove(std::u8string_view profile);

    void prepend_current_per_file_settings(PerFileSettings settings);
    [[nodiscard]] auto replace_current_per_file_settings(std::u8string_view pattern, PerFileSettings settings)
        -> bool;
    [[nodiscard]] auto remove_current_per_file_settings(std::u8string_view pattern) -> bool;
    [[nodiscard]] auto move_current_per_file_settings(std::size_t source, std::size_t destination) -> bool;
    [[nodiscard]] auto rename_current_per_file_settings(std::u8string_view old_pattern,
                                                        std::u8string_view new_pattern) -> bool;
    [[nodiscard]] auto current_profile_json() -> std::string;
    [[nodiscard]] auto save_to_rust_store() const -> bool;

    [[nodiscard]] static auto make_base() -> Settings;

    [[nodiscard]] static auto config_directory() noexcept -> std::filesystem::path;
    [[nodiscard]] static auto state_directory() noexcept -> std::filesystem::path;

    // NOLINTNEXTLINE(cppcoreguidelines-non-private-member-variables-in-classes)
    GuiSettings gui{};

private:
    friend auto load_settings() -> Settings;

    std::vector<std::pair<std::u8string, Profile>> profiles_;
    size_t current_profile_index_ = 0;
    mutable void *rust_store_{};

    void release_rust_store() noexcept;
    void ensure_rust_store() const;
    [[nodiscard]] auto projection_json() const -> std::string;
    void apply_rust_snapshot(std::string_view snapshot, bool apply_gui = false);

public:
    NLOHMANN_DEFINE_TYPE_INTRUSIVE(Settings, gui, profiles_, current_profile_index_)
};

[[nodiscard]] auto current_per_file_settings(const Settings &sets) -> const PerFileSettings &;

[[nodiscard]] auto save_settings(const Settings &settings) -> bool;

/// @brief Loads settings from the default location.
/// @return The loaded settings or a default-constructed Settings object if the file could not be
/// loaded.
[[nodiscard]] auto load_settings() -> Settings;

} // namespace cao
