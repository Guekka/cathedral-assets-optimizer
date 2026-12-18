/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "main_process.hpp"

#include <btu/common/games.hpp>
#include <btu/common/metaprogramming.hpp>
#include <btu/common/string.hpp>
#include <btu/hkx/anim.hpp>
#include <btu/nif/detail/common.hpp>
#include <btu/nif/mesh.hpp>
#include <btu/nif/optimize.hpp>
#include <btu/tex/optimize.hpp>
#include <flux.hpp>
#include <fmt/format.h>
#include <plog/Log.h>
#include <tl/expected.hpp>

#include <string_view>

template<>
struct fmt::formatter<btu::Game> : fmt::formatter<std::string_view>
{
    [[maybe_unused]] auto format(const btu::Game &game, format_context &ctx) const
    {
        const auto *game_str = [game] {
            switch (game)
            {
                case btu::Game::TES3: return "Morrowind";
                case btu::Game::TES4: return "Oblivion";
                case btu::Game::FNV: return "Fallout New Vegas";
                case btu::Game::SLE: return "Skyrim LE";
                case btu::Game::SSE: return "Skyrim SE";
                case btu::Game::FO4: return "Fallout 4";
                case btu::Game::Custom: return "Custom";
                default:
                {
                    assert(false && "formatter<btu::Game>: unreachable");
                    return "Invalid";
                }
            }
        }();

        return fmt::formatter<std::string_view>::format(game_str, ctx);
    }
};

namespace cao {
auto guess_file_type(const std::filesystem::path &path) noexcept -> std::optional<FileType>
{
    const auto extension = btu::common::to_lower(path.extension().u8string());
    if (extension == u8".nif")
        return FileType::Mesh;
    if (extension == u8".dds" || extension == u8".tga")
        return FileType::Texture;
    if (extension == u8".hkx")
        return FileType::Animation;

    return std::nullopt;
}

[[nodiscard]] auto steps_are_empty(const btu::nif::OptimizationSteps &steps) noexcept -> bool
{
    return !steps.format && !steps.rename_referenced_textures
           && steps.headpart == btu::nif::HeadpartStatus::No && !steps.optimize;
}

[[nodiscard]] auto human_readable_step_string(const btu::nif::OptimizationSteps &steps) noexcept
    -> std::string
{
    auto strs = std::vector<std::string>{};

    if (steps.format)
        strs.emplace_back(fmt::format("format: {}", steps.format.value()));
    if (steps.rename_referenced_textures)
        strs.emplace_back("rename textures tga -> dds");
    if (steps.headpart == btu::nif::HeadpartStatus::Yes)
        strs.emplace_back("processing as headpart");
    if (steps.optimize)
        strs.emplace_back("optimizing");

    return flux::from_crange(strs).flatten_with(std::string(", ")).to<std::string>();
}

void log_file_processing(const std::filesystem::path &path, std::string_view steps) noexcept
{
    PLOGI << fmt::format("Processing file: {}. Steps: {}", path.string(), steps);
}

void log_file_no_work_required(const std::filesystem::path &path) noexcept
{
    PLOGV << fmt::format("No work required for file: {}", path.string());
}

[[nodiscard]] auto process_mesh(btu::modmanager::ModFile &&file,
                                const btu::nif::Settings &settings,
                                const OptimizeType type) noexcept
    -> tl::expected<std::vector<std::byte>, btu::common::Error>
{
    if (type == OptimizeType::None)
        return tl::make_unexpected(btu::common::Error(k_error_no_work_required));

    return file.content
        ->and_then(
            [&file](std::vector<std::byte> content) { return btu::nif::load(file.relative_path, content); })
        .and_then([&](auto &&nif) -> tl::expected<btu::nif::Mesh, btu::common::Error> {
            auto steps = btu::nif::compute_optimization_steps(nif, settings);

            if (steps_are_empty(steps))
            {
                log_file_no_work_required(file.relative_path);
                return tl::make_unexpected(btu::common::Error(k_error_no_work_required));
            }

            if (type == OptimizeType::Forced)
                steps.format = std::optional(settings.target_game); // force conversion

            log_file_processing(file.relative_path, human_readable_step_string(steps));

            if (type == OptimizeType::DryRun)
                return nif;

            return btu::nif::optimize(BTU_FWD(nif), steps);
        })
        .and_then([type](auto &&nif) -> tl::expected<std::vector<std::byte>, btu::common::Error> {
            if (type == OptimizeType::DryRun)
                return tl::make_unexpected(btu::common::Error(k_error_no_work_required));

            return btu::nif::save(BTU_FWD(nif));
        });
}

[[nodiscard]] auto process_texture(btu::modmanager::ModFile &&file,
                                   const btu::tex::Settings &settings,
                                   const OptimizeType type) noexcept
    -> tl::expected<std::vector<std::byte>, btu::common::Error>
{
    if (type == OptimizeType::None)
        return tl::make_unexpected(btu::common::Error(k_error_no_work_required));

    const auto mode = type == OptimizeType::DryRun   ? btu::tex::ProcessMode::DryRun
                      : type == OptimizeType::Forced ? btu::tex::ProcessMode::Forced
                                                     : btu::tex::ProcessMode::Normal;

    return file.content->and_then(
        [&](auto &&content) -> tl::expected<std::vector<std::byte>, btu::common::Error> {
            auto result = btu::tex::process_texture(file.relative_path, content, settings, mode);
            if (!result)
            {
                PLOGE << fmt::format("Failed to process texture {}: {}",
                                     file.relative_path.string(),
                                     result.error());
                return tl::make_unexpected(
                    btu::common::Error(std::make_error_code(std::errc::invalid_argument)));
            }

            if (result->status == btu::tex::ProcessStatus::NoWork)
            {
                log_file_no_work_required(file.relative_path);
                return tl::make_unexpected(btu::common::Error(k_error_no_work_required));
            }

            log_file_processing(file.relative_path, result->steps);
            if (result->status == btu::tex::ProcessStatus::DryRun)
                return tl::make_unexpected(btu::common::Error(k_error_no_work_required));

            return std::move(result->data);
        });
}

[[nodiscard]] auto process_animation(btu::modmanager::ModFile &&file,
                                     btu::Game hkx_target,
                                     OptimizeType type) noexcept
    -> tl::expected<std::vector<std::byte>, btu::common::Error>
{
    if (type == OptimizeType::None)
        return tl::make_unexpected(btu::common::Error(k_error_no_work_required));

    auto exe = btu::hkx::AnimExe::make("data"); // TODO: make this configurable
    if (!exe)
        return tl::make_unexpected(exe.error());

    if (type == OptimizeType::DryRun)
    {
        PLOGI << std::format("{} might be optimized", file.relative_path.string());
        return tl::make_unexpected(btu::common::Error(k_error_no_work_required));
    }

    return file.content->and_then(
        [&](std::vector<std::byte> content) { return exe->convert(hkx_target, content); });
}

auto process_file(btu::modmanager::ModFile &&file, const Settings &settings) noexcept
    -> tl::expected<std::vector<std::byte>, btu::common::Error>
{
    const auto type       = guess_file_type(file.relative_path);
    const auto &file_sets = settings.current_profile().get_per_file_settings(file.relative_path);

    if (!type)
        return tl::make_unexpected(btu::common::Error(k_error_no_work_required)); // TODO: better error

    const auto get_optimize_type = [settings](OptimizeType opt_type) {
        auto dry_run         = settings.current_profile().dry_run;
        auto should_optimize = opt_type != OptimizeType::None;
        return (dry_run && should_optimize) ? OptimizeType::DryRun : opt_type;
    };

    switch (type.value())
    {
        case FileType::Mesh:
            return process_mesh(std::move(file), file_sets.nif, get_optimize_type(file_sets.nif_optimize));
        case FileType::Texture:
            return process_texture(std::move(file), file_sets.tex, get_optimize_type(file_sets.tex_optimize));
        case FileType::Animation:
            return process_animation(std::move(file),
                                     file_sets.hkx_target,
                                     get_optimize_type(file_sets.hkx_optimize));
    }
    return tl::make_unexpected(btu::common::Error(k_unreachable));
}
} // namespace cao
