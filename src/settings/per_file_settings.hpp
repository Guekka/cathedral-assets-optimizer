/* Copyright (C) 2020 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
#pragma once

#include "settings/domain_types.hpp"

#include <string>
#include <utility>

namespace cao {
class Pattern
{
public:
    enum class Type : std::uint8_t
    {
        Wildcard,
        Regex,
    };

    explicit Pattern(std::u8string pattern, const Type type = Type::Wildcard)
        : pattern_(std::move(pattern))
        , type_(type)
    {
    }

    [[nodiscard]] auto text() const noexcept -> std::u8string { return pattern_; }

    [[nodiscard]] auto type() const noexcept -> Type { return type_; }

    [[maybe_unused]] friend void to_json(nlohmann::json &j, const Pattern &p)
    {
        j["pattern"] = p.pattern_;
        j["type"]    = static_cast<std::uint8_t>(p.type_);
    }

    [[maybe_unused]] friend void from_json(const nlohmann::json &j, Pattern &p)
    {
        const auto type = j.at("type").get<std::uint8_t>();
        p               = Pattern{j.at("pattern").get<std::u8string>(), static_cast<Type>(type)};
    }

private:
    std::u8string pattern_;
    Type type_ = Type::Wildcard;
};

const auto k_default_pattern = Pattern{u8"*"}; // NOLINT(cert-err58-cpp)

enum class OptimizeType : std::uint8_t
{
    None,
    DryRun,
    Normal,
    Forced,
};

struct PerFileSettings
{
    bool pack = true;

    OptimizeType tex_optimize = OptimizeType::Normal;
    TextureSettings tex{};

    OptimizeType nif_optimize = OptimizeType::Normal;
    NifSettings nif{};

    OptimizeType hkx_optimize = OptimizeType::Normal;
    Game hkx_target           = Game::SSE;

    Pattern pattern = k_default_pattern;
};

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(
    PerFileSettings, pack, tex_optimize, tex, nif_optimize, nif, hkx_optimize, hkx_target, pattern)

} // namespace cao
