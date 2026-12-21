#pragma once

#include <cstdint>
#include <string>
#include <string_view>

namespace cao::settings_detail {
enum class RustJsonRequest : std::uint8_t
{
    DefaultProfile    = 0,
    DefaultSettings   = 1,
    NormalizeProfile  = 2,
    NormalizeSettings = 3,
    ProfileForModPath = 4,
    ConfigDirectory   = 7,
    StateDirectory    = 8,
    LoadProfileFile   = 14,
};

enum class RustStoreRequest : std::uint8_t
{
    Initialize            = 0,
    Drop                  = 1,
    Snapshot              = 2,
    Save                  = 3,
    CurrentProfile        = 4,
    InitializeDefault     = 5,
    LoadSettingsFile      = 6,
    ReplaceCurrentProfile = 7,
    ReplaceCurrentPerFile = 8,
    CreateProfile         = 9,
    RemoveProfile         = 10,
    SelectProfile         = 11,
    GetProfile            = 12,
    ListProfiles          = 13,
    PrependPerFile        = 14,
    RemovePerFile         = 15,
    MovePerFile           = 16,
    RenamePerFile         = 17,
    UpdateGui             = 18,
};

[[nodiscard]] auto rust_profile_json(RustJsonRequest request,
                                     std::uint8_t target_game,
                                     std::string_view input = {}) -> std::string;
[[nodiscard]] auto rust_settings_store_call(void **store,
                                            RustStoreRequest request,
                                            std::string_view input = {}) -> std::string;
void rust_settings_store_drop(void **store) noexcept;
} // namespace cao::settings_detail
