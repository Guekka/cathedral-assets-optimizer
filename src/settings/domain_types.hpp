#pragma once

#include "settings/base_types.hpp"

#include <cstddef>
#include <cstdint>
#include <string>
#include <variant>
#include <vector>

namespace cao {
struct Dimension
{
    std::size_t w{};
    std::size_t h{};
    auto operator<=>(const Dimension &) const noexcept = default;
};

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(Dimension, w, h)

struct ResizeRatio
{
    std::uint8_t ratio{};
    Dimension min;
};

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(ResizeRatio, ratio, min)

using ResizeSpec = std::variant<std::monostate, ResizeRatio, Dimension>;

struct TextureSettings
{
    Game game{Game::SSE};
    bool compress{};
    ResizeSpec resize;
    bool mipmaps{true};
    std::vector<std::u8string> landscape_textures;
};

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(
    TextureSettings, game, compress, resize, mipmaps, landscape_textures)

struct NifSettings
{
    Game target_game{Game::SSE};
    std::vector<std::u8string> headpart_meshes;
    bool rename_referenced_textures{};
    bool optimize{};
};

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(NifSettings, target_game, rename_referenced_textures, optimize)
} // namespace cao
