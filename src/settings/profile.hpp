/* Copyright (C) 2020 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
#pragma once

#include "base_types.hpp"
#include "per_file_settings.hpp"
#include "settings/domain_types.hpp"

#include <nlohmann/json.hpp>

#include <filesystem>

namespace cao {
enum class BsaOperation : std::uint8_t
{
    None,
    Create,
    Extract,
};

class Profile
{
public:
    BsaOperation bsa_operation  = BsaOperation::None;
    bool bsa_make_dummy_plugins = true;
    bool bsa_remove_files       = true;
    bool bsa_allow_compression  = true;
    bool bsa_make_overrides     = false;

    bool dry_run = false;

    uint32_t gpu_index{
        0}; // Retained for compatibility with existing profile files; the Rust backend is CPU-only.

    OptimizationMode optimization_mode = OptimizationMode::SingleMod;
    Game target_game                   = Game::SSE;

    std::filesystem::path input_path;

    std::vector<std::u8string> mods_blacklist;

    [[nodiscard]] auto per_file_settings() const noexcept -> std::vector<const PerFileSettings *>
    {
        std::vector<const PerFileSettings *> result;
        for (const auto &settings : per_file_settings_)
            result.push_back(&settings);

        result.push_back(&base_per_file_settings_);

        return result;
    }

    [[nodiscard]] static auto make_base(Game game) -> Profile;

private:
    PerFileSettings base_per_file_settings_;
    std::vector<PerFileSettings> per_file_settings_;

public:
    friend void to_json(nlohmann::json &json, const Profile &profile);
    friend void from_json(const nlohmann::json &json, Profile &profile);
};

NLOHMANN_JSON_SERIALIZE_ENUM(BsaOperation,
                             {{BsaOperation::None, nullptr},
                              {BsaOperation::Create, "create"},
                              {BsaOperation::Extract, "extract"}})

inline void to_json(nlohmann::json &json, const Profile &profile)
{
    json = nlohmann::json{{"bsa_operation", profile.bsa_operation},
                          {"bsa_make_dummy_plugins", profile.bsa_make_dummy_plugins},
                          {"bsa_allow_compression", profile.bsa_allow_compression},
                          {"bsa_make_overrides", profile.bsa_make_overrides},
                          {"dry_run", profile.dry_run},
                          {"gpu_index", profile.gpu_index},
                          {"optimization_mode", profile.optimization_mode},
                          {"target_game", profile.target_game},
                          {"input_path", profile.input_path},
                          {"mods_blacklist", profile.mods_blacklist},
                          {"base_per_file_settings_", profile.base_per_file_settings_},
                          {"per_file_settings_", profile.per_file_settings_}};
}

inline void from_json(const nlohmann::json &json, Profile &profile)
{
    json.at("bsa_operation").get_to(profile.bsa_operation);
    json.at("bsa_make_dummy_plugins").get_to(profile.bsa_make_dummy_plugins);
    if (json.contains("bsa_remove_files"))
        json.at("bsa_remove_files").get_to(profile.bsa_remove_files);
    json.at("bsa_allow_compression").get_to(profile.bsa_allow_compression);
    json.at("bsa_make_overrides").get_to(profile.bsa_make_overrides);
    json.at("dry_run").get_to(profile.dry_run);
    json.at("gpu_index").get_to(profile.gpu_index);
    json.at("optimization_mode").get_to(profile.optimization_mode);
    json.at("target_game").get_to(profile.target_game);
    json.at("input_path").get_to(profile.input_path);
    json.at("mods_blacklist").get_to(profile.mods_blacklist);
    json.at("base_per_file_settings_").get_to(profile.base_per_file_settings_);
    json.at("per_file_settings_").get_to(profile.per_file_settings_);
}

} // namespace cao
