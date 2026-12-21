/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "logger.hpp"

#include "rust_core_ffi.hpp"

#include <cstdint>

namespace cao {

auto init_logging() noexcept -> bool
{
    return cao_core_log_init() != 0;
}

void log_message(const LogLevel level,
                 const std::string_view message,
                 const std::source_location location) noexcept
{
    const auto function = std::string_view(location.function_name());
    static_cast<void>(
        cao_core_log_message(static_cast<std::uint8_t>(level),
                             {reinterpret_cast<const std::uint8_t *>(message.data()), message.size()},
                             {reinterpret_cast<const std::uint8_t *>(function.data()), function.size()},
                             location.line()));
}
} // namespace cao
