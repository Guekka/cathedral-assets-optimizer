/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "manager.hpp"

#include "rust_core_ffi.hpp"

#include <functional>
#include <string>
#include <utility>

namespace cao {
namespace {
[[nodiscard]] auto native_path(const std::filesystem::path &path) noexcept -> CaoCoreNativePath
{
    const auto &native = path.native();
    return {native.data(), native.size()};
}

[[nodiscard]] auto path_from_rust(const CaoCoreNativePath path) -> std::filesystem::path
{
    if (path.len == 0)
        return {};
#ifdef _WIN32
    static_assert(sizeof(wchar_t) == sizeof(std::uint16_t));
    return std::filesystem::path(std::wstring(static_cast<const wchar_t *>(path.data), path.len));
#else
    return std::filesystem::path(std::string(static_cast<const char *>(path.data), path.len));
#endif
}

struct GuiRunContext
{
    std::stop_token stop_token;
    std::function<void(std::size_t)> files_counted;
    std::function<void(const std::filesystem::path &, std::size_t)> file_processed;
};

extern "C" auto gui_stop_requested(void *context) noexcept -> std::uint8_t
{
    if (context == nullptr)
        return 1;
    return static_cast<GuiRunContext *>(context)->stop_token.stop_requested() ? 1 : 0;
}

extern "C" void gui_files_counted(void *context, const std::size_t count) noexcept
{
    if (context == nullptr)
        return;
    try
    {
        static_cast<GuiRunContext *>(context)->files_counted(count);
    }
    catch (...)
    {
    }
}

extern "C" void gui_file_processed(void *context,
                                   const CaoCoreNativePath path,
                                   const std::size_t count) noexcept
{
    if (context == nullptr)
        return;
    try
    {
        static_cast<GuiRunContext *>(context)->file_processed(path_from_rust(path), count);
    }
    catch (...)
    {
    }
}

} // namespace

void Manager::run_optimization(Settings settings, std::stop_token stop_token)
{
    const auto &profile = settings.current_profile();

    auto gui_context = GuiRunContext{
        .stop_token    = stop_token,
        .files_counted = [this](const std::size_t count) { emit files_counted(count); },
        .file_processed =
            [this](const std::filesystem::path &path, const std::size_t count) {
                for (std::size_t i = 0; i < count; ++i)
                    emit_progress_rate_limited(path);
            },
    };
    const auto callbacks = CaoCoreGuiCallbacks{
        .context        = &gui_context,
        .stop_requested = gui_stop_requested,
        .files_counted  = gui_files_counted,
        .file_processed = gui_file_processed,
    };
    const auto config_json = settings.current_profile_json();
    static_cast<void>(
        cao_core_run_manager(native_path(profile.input_path),
                             {reinterpret_cast<const std::uint8_t *>(config_json.data()), config_json.size()},
                             &callbacks));
    emit end();
}

void Manager::emit_progress_rate_limited(const std::filesystem::path &path)
{
    ++files_processed_since_last_emissions_;
    constexpr auto emit_every = std::chrono::milliseconds(200);

    const auto now = std::chrono::steady_clock::now();
    if (now - last_emission_.load() > emit_every)
    {
        last_emission_.store(now);
        emit files_processed(path, files_processed_since_last_emissions_);
        files_processed_since_last_emissions_ = 0;
    }
}
} // namespace cao
