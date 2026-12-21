/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "settings/settings.hpp"

#include "settings/rust_adapter.hpp"

#include <utility>

namespace cao {

Settings::~Settings()
{
    release_rust_store();
}

Settings::Settings(const Settings &other)
    : gui(other.gui)
    , profiles_(other.profiles_)
    , current_profile_index_(other.current_profile_index_)
{
    if (other.rust_store_ != nullptr)
    {
        try
        {
            const auto snapshot
                = settings_detail::rust_settings_store_call(&other.rust_store_,
                                                            settings_detail::RustStoreRequest::Snapshot);
            static_cast<void>(
                settings_detail::rust_settings_store_call(&rust_store_,
                                                          settings_detail::RustStoreRequest::Initialize,
                                                          snapshot));
            apply_rust_snapshot(snapshot);
            gui = other.gui;
        }
        catch (...)
        {
            release_rust_store();
            throw;
        }
    }
}

Settings::Settings(Settings &&other) noexcept
    : gui(std::move(other.gui))
    , profiles_(std::move(other.profiles_))
    , current_profile_index_(other.current_profile_index_)
    , rust_store_(std::exchange(other.rust_store_, nullptr))
{
}

auto Settings::operator=(const Settings &other) -> Settings &
{
    if (this == &other)
        return *this;

    release_rust_store();
    gui                    = other.gui;
    profiles_              = other.profiles_;
    current_profile_index_ = other.current_profile_index_;
    if (other.rust_store_ != nullptr)
    {
        const auto snapshot
            = settings_detail::rust_settings_store_call(&other.rust_store_,
                                                        settings_detail::RustStoreRequest::Snapshot);
        static_cast<void>(
            settings_detail::rust_settings_store_call(&rust_store_,
                                                      settings_detail::RustStoreRequest::Initialize,
                                                      snapshot));
        apply_rust_snapshot(snapshot);
        gui = other.gui;
    }
    return *this;
}

auto Settings::operator=(Settings &&other) noexcept -> Settings &
{
    if (this == &other)
        return *this;

    release_rust_store();
    gui                    = std::move(other.gui);
    profiles_              = std::move(other.profiles_);
    current_profile_index_ = other.current_profile_index_;
    rust_store_            = std::exchange(other.rust_store_, nullptr);
    return *this;
}

void Settings::release_rust_store() noexcept
{
    settings_detail::rust_settings_store_drop(&rust_store_);
}

[[nodiscard]] auto Settings::projection_json() const -> std::string
{
    auto projection = nlohmann::json(*this);
    auto &profiles  = projection.at("profiles_");
    if (!profiles.is_array() || profiles.size() != profiles_.size())
        throw std::logic_error("Qt settings projection has an inconsistent profile list");

    for (std::size_t index = 0; index < profiles_.size(); ++index)
        profiles[index][1]["bsa_remove_files"] = profiles_[index].second.bsa_remove_files;
    return projection.dump();
}

void Settings::ensure_rust_store() const
{
    if (rust_store_ != nullptr)
        return;
    const auto projection = projection_json();
    static_cast<void>(settings_detail::rust_settings_store_call(&rust_store_,
                                                                settings_detail::RustStoreRequest::Initialize,
                                                                projection));
}

void Settings::apply_rust_snapshot(const std::string_view snapshot, const bool apply_gui)
{
    auto projection = nlohmann::json::parse(snapshot).get<Settings>();
    if (apply_gui)
        gui = std::move(projection.gui);
    profiles_              = std::move(projection.profiles_);
    current_profile_index_ = projection.current_profile_index_;
}

void Settings::create_profile(std::u8string profile_name, Profile base_profile)
{
    ensure_rust_store();
    auto profile_json                = nlohmann::json(base_profile);
    profile_json["bsa_remove_files"] = base_profile.bsa_remove_files;
    const auto request = nlohmann::json{{"name", profile_name}, {"profile", std::move(profile_json)}}.dump();
    const auto response
        = settings_detail::rust_settings_store_call(&rust_store_,
                                                    settings_detail::RustStoreRequest::CreateProfile,
                                                    request);
    apply_rust_snapshot(nlohmann::json::parse(response).at("settings").dump());
}

void Settings::replace_current_profile(Profile profile)
{
    ensure_rust_store();
    auto profile_json                = nlohmann::json(profile);
    profile_json["bsa_remove_files"] = profile.bsa_remove_files;
    const auto request               = nlohmann::json{{"profile", std::move(profile_json)}}.dump();
    const auto snapshot
        = settings_detail::rust_settings_store_call(&rust_store_,
                                                    settings_detail::RustStoreRequest::ReplaceCurrentProfile,
                                                    request);
    apply_rust_snapshot(snapshot);
}

auto Settings::current_profile() const noexcept -> const Profile &
{
    return profiles_.at(current_profile_index_).second;
}

auto Settings::current_profile_name() const noexcept -> std::u8string_view
{
    return profiles_.at(current_profile_index_).first;
}

void Settings::remove(std::u8string_view profile)
{
    ensure_rust_store();
    const auto request = nlohmann::json{{"name", profile}}.dump();
    const auto response
        = settings_detail::rust_settings_store_call(&rust_store_,
                                                    settings_detail::RustStoreRequest::RemoveProfile,
                                                    request);
    apply_rust_snapshot(nlohmann::json::parse(response).at("settings").dump());
}

auto Settings::set_current_profile(std::u8string_view profile) -> bool
{
    ensure_rust_store();
    const auto request  = nlohmann::json{{"name", profile}}.dump();
    const auto response = nlohmann::json::parse(
        settings_detail::rust_settings_store_call(&rust_store_,
                                                  settings_detail::RustStoreRequest::SelectProfile,
                                                  request));
    apply_rust_snapshot(response.at("settings").dump());
    return response.at("changed").get<bool>();
}

auto Settings::get_profile(std::u8string_view profile_name) const -> std::optional<Profile>
{
    ensure_rust_store();
    const auto request  = nlohmann::json{{"name", profile_name}}.dump();
    const auto response = nlohmann::json::parse(
        settings_detail::rust_settings_store_call(&rust_store_,
                                                  settings_detail::RustStoreRequest::GetProfile,
                                                  request));
    if (response.is_null())
        return std::nullopt;
    return response.get<Profile>();
}

auto Settings::make_base() -> Settings
{
    auto settings = Settings{};
    const auto snapshot
        = settings_detail::rust_settings_store_call(&settings.rust_store_,
                                                    settings_detail::RustStoreRequest::InitializeDefault);
    settings.apply_rust_snapshot(snapshot, /*apply_gui=*/true);
    return settings;
}

auto Settings::config_directory() noexcept -> std::filesystem::path
{
    try
    {
        const auto json = settings_detail::rust_profile_json(settings_detail::RustJsonRequest::ConfigDirectory,
                                                             0);
        return nlohmann::json::parse(json).get<std::filesystem::path>();
    }
    catch (const std::exception &)
    {
        return std::filesystem::absolute("config");
    }
}

auto Settings::state_directory() noexcept -> std::filesystem::path
{
    try
    {
        const auto json = settings_detail::rust_profile_json(settings_detail::RustJsonRequest::StateDirectory,
                                                             0);
        return nlohmann::json::parse(json).get<std::filesystem::path>();
    }
    catch (const std::exception &)
    {
        return std::filesystem::absolute("state");
    }
}

auto Settings::list_profiles() const -> std::vector<std::u8string>
{
    ensure_rust_store();
    const auto response
        = settings_detail::rust_settings_store_call(&rust_store_,
                                                    settings_detail::RustStoreRequest::ListProfiles,
                                                    "{}");
    return nlohmann::json::parse(response).get<std::vector<std::u8string>>();
}

void Settings::prepend_current_per_file_settings(PerFileSettings per_file_settings)
{
    ensure_rust_store();
    const auto request = nlohmann::json{{"per_file_settings", per_file_settings}}.dump();
    const auto response
        = settings_detail::rust_settings_store_call(&rust_store_,
                                                    settings_detail::RustStoreRequest::PrependPerFile,
                                                    request);
    apply_rust_snapshot(nlohmann::json::parse(response).at("settings").dump());
}

auto Settings::replace_current_per_file_settings(const std::u8string_view pattern,
                                                 PerFileSettings per_file_settings) -> bool
{
    ensure_rust_store();
    const auto request  = nlohmann::json{{"name", pattern}, {"per_file_settings", per_file_settings}}.dump();
    const auto response = nlohmann::json::parse(
        settings_detail::rust_settings_store_call(&rust_store_,
                                                  settings_detail::RustStoreRequest::ReplaceCurrentPerFile,
                                                  request));
    if (response.contains("snapshot"))
        apply_rust_snapshot(response.at("snapshot").dump());
    return response.at("changed").get<bool>();
}

auto Settings::remove_current_per_file_settings(const std::u8string_view pattern) -> bool
{
    ensure_rust_store();
    const auto request  = nlohmann::json{{"name", pattern}}.dump();
    const auto response = nlohmann::json::parse(
        settings_detail::rust_settings_store_call(&rust_store_,
                                                  settings_detail::RustStoreRequest::RemovePerFile,
                                                  request));
    apply_rust_snapshot(response.at("settings").dump());
    return response.at("changed").get<bool>();
}

auto Settings::move_current_per_file_settings(const std::size_t source, const std::size_t destination) -> bool
{
    ensure_rust_store();
    const auto request  = nlohmann::json{{"source_index", source}, {"destination_index", destination}}.dump();
    const auto response = nlohmann::json::parse(
        settings_detail::rust_settings_store_call(&rust_store_,
                                                  settings_detail::RustStoreRequest::MovePerFile,
                                                  request));
    apply_rust_snapshot(response.at("settings").dump());
    return response.at("changed").get<bool>();
}

auto Settings::rename_current_per_file_settings(const std::u8string_view old_pattern,
                                                const std::u8string_view new_pattern) -> bool
{
    ensure_rust_store();
    const auto request  = nlohmann::json{{"name", old_pattern}, {"new_name", new_pattern}}.dump();
    const auto response = nlohmann::json::parse(
        settings_detail::rust_settings_store_call(&rust_store_,
                                                  settings_detail::RustStoreRequest::RenamePerFile,
                                                  request));
    apply_rust_snapshot(response.at("settings").dump());
    return response.at("changed").get<bool>();
}

auto Settings::current_profile_json() -> std::string
{
    ensure_rust_store();
    return settings_detail::rust_settings_store_call(&rust_store_,
                                                     settings_detail::RustStoreRequest::CurrentProfile);
}

auto Settings::save_to_rust_store() const -> bool
{
    try
    {
        ensure_rust_store();
        const auto gui_json = nlohmann::json{{"gui", gui}}.dump();
        static_cast<void>(
            settings_detail::rust_settings_store_call(&rust_store_,
                                                      settings_detail::RustStoreRequest::UpdateGui,
                                                      gui_json));
        const auto response
            = settings_detail::rust_settings_store_call(&rust_store_, settings_detail::RustStoreRequest::Save);
        return nlohmann::json::parse(response).get<bool>();
    }
    catch (const std::exception &)
    {
        return false;
    }
}

auto load_settings() -> Settings
{
    auto settings = Settings{};
    try
    {
        const auto snapshot
            = settings_detail::rust_settings_store_call(&settings.rust_store_,
                                                        settings_detail::RustStoreRequest::LoadSettingsFile);
        settings.apply_rust_snapshot(snapshot, /*apply_gui=*/true);
        return settings;
    }
    catch (const std::exception &)
    {
        return Settings::make_base();
    }
}

auto save_settings(const Settings &settings) -> bool
{
    return settings.save_to_rust_store();
}

auto current_per_file_settings(const Settings &sets) -> const PerFileSettings &
{
    const auto &profile          = sets.current_profile();
    const auto &selected_pattern = sets.gui.selected_pattern;

    auto per_file_settings = profile.per_file_settings();

    const auto it = std::ranges::find_if(per_file_settings, [selected_pattern](const auto *pfs) {
        return pfs->pattern.text() == selected_pattern;
    });

    if (it == per_file_settings.end())
        throw std::logic_error("This should never happen");

    return **it;
}

} // namespace cao
