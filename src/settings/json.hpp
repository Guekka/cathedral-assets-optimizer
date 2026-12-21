/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
#pragma once

#include <nlohmann/json.hpp>

#include <fstream>
#include <filesystem>
#include <iterator>
#include <optional>
#include <string>
#include <string_view>
#include <stdexcept>
#include <variant>

namespace cao::json_detail {
template<std::size_t N>
struct VariantSwitch
{
    template<typename Variant>
    static void set(int index, const nlohmann::json &value, Variant &variant)
    {
        if (index == static_cast<int>(N))
            variant = value.get<std::variant_alternative_t<N, Variant>>();
        else
            VariantSwitch<N - 1>::set(index, value, variant);
    }
};

template<>
struct VariantSwitch<0>
{
    template<typename Variant>
    static void set(int index, const nlohmann::json &value, Variant &variant)
    {
        if (index == 0)
            variant = value.get<std::variant_alternative_t<0, Variant>>();
        else
            throw std::runtime_error("invalid serialized variant index");
    }
};

inline auto utf8_bytes(std::u8string_view value) -> std::string
{
    return {reinterpret_cast<const char *>(value.data()), value.size()};
}
} // namespace cao::json_detail

namespace nlohmann {
template<>
struct adl_serializer<std::u8string>
{
    static void to_json(json &value, const std::u8string &text) { value = cao::json_detail::utf8_bytes(text); }

    static void from_json(const json &value, std::u8string &text)
    {
        const auto bytes = value.get<std::string>();
        text.assign(reinterpret_cast<const char8_t *>(bytes.data()), bytes.size());
    }
};

template<>
struct adl_serializer<std::u8string_view>
{
    static void to_json(json &value, const std::u8string_view text)
    {
        value = cao::json_detail::utf8_bytes(text);
    }
};

template<typename... Types>
struct adl_serializer<std::variant<Types...>>
{
    static void to_json(json &value, const std::variant<Types...> &variant)
    {
        std::visit(
            [&](const auto &item) {
                value["index"] = variant.index();
                value["value"] = item;
            },
            variant);
    }

    static void from_json(const json &value, std::variant<Types...> &variant)
    {
        cao::json_detail::VariantSwitch<sizeof...(Types) - 1>::set(
            value.at("index").get<int>(), value.at("value"), variant);
    }
};

template<>
struct adl_serializer<std::monostate>
{
    static void to_json(json &value, std::monostate) { value = nullptr; }
    static void from_json(const json &, std::monostate &) {}
};
} // namespace nlohmann

namespace cao::json {

[[nodiscard]] inline auto read_text_from_file(const std::filesystem::path &filepath)
    -> std::optional<std::string>
{
    try
    {
        std::ifstream stream(filepath, std::ios::in | std::ios::binary);
        if (!stream)
            return {};

        return std::string(std::istreambuf_iterator<char>{stream}, std::istreambuf_iterator<char>{});
    }
    catch (const std::exception &)
    {
        return {};
    }
}

[[nodiscard]] inline auto save_to_file(const nlohmann::json &json, const std::filesystem::path &filepath)
    -> bool
{
    std::fstream stream(filepath, std::fstream::out);
    if (!stream)
        return false;

    stream << json.dump(4);
    return true;
}

} // namespace cao::json
