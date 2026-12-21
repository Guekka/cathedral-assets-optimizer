/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#pragma once

#include <cstdint>
#include <source_location>
#include <string_view>

namespace cao {

constexpr auto k_log_file_name = "cao.log";

enum class LogLevel : std::uint8_t
{
    Fatal   = 1,
    Error   = 2,
    Warning = 3,
    Info    = 4,
    Debug   = 5,
    Verbose = 6,
};

[[nodiscard]] auto init_logging() noexcept -> bool;
void log_message(LogLevel level,
                 std::string_view message,
                 std::source_location location = std::source_location::current()) noexcept;
} // namespace cao
