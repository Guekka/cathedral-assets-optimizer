#include "settings/rust_adapter.hpp"

#include "rust_core_ffi.hpp"

#include <nlohmann/json.hpp>

#include <stdexcept>
#include <string>

namespace cao::settings_detail {
namespace {
struct JsonOutput
{
    std::string value;
    bool received{};
};

extern "C" void receive_json(void *context, const CaoCoreSlice bytes) noexcept
{
    if (context == nullptr || (bytes.data == nullptr && bytes.len != 0))
        return;

    try
    {
        auto &output = *static_cast<JsonOutput *>(context);
        output.value.assign(reinterpret_cast<const char *>(bytes.data), bytes.len);
        output.received = true;
    }
    catch (...)
    {
    }
}
} // namespace

auto rust_profile_json(const RustJsonRequest request,
                       const std::uint8_t target_game,
                       const std::string_view input) -> std::string
{
    auto output            = JsonOutput{};
    const auto initialized = cao_core_profile_json(static_cast<std::uint8_t>(request),
                                                   target_game,
                                                   {reinterpret_cast<const std::uint8_t *>(input.data()),
                                                    input.size()},
                                                   &output,
                                                   receive_json);
    if (initialized == 0 || !output.received)
        throw std::runtime_error("Rust core profile/settings operation failed");
    const auto response = nlohmann::json::parse(output.value);
    if (response.is_object() && response.contains("__cao_error"))
        throw std::runtime_error(response.at("__cao_error").get<std::string>());
    return output.value;
}

auto rust_settings_store_call(void **store, const RustStoreRequest request, const std::string_view input)
    -> std::string
{
    auto output            = JsonOutput{};
    const auto initialized = cao_core_settings_store(store,
                                                     static_cast<std::uint8_t>(request),
                                                     {reinterpret_cast<const std::uint8_t *>(input.data()),
                                                      input.size()},
                                                     &output,
                                                     receive_json);
    if (initialized == 0 || !output.received)
        throw std::runtime_error("Rust settings store operation failed");
    const auto response = nlohmann::json::parse(output.value);
    if (response.is_object() && response.contains("__cao_error"))
        throw std::runtime_error(response.at("__cao_error").get<std::string>());
    return output.value;
}

void rust_settings_store_drop(void **store) noexcept
{
    if (store == nullptr || *store == nullptr)
        return;
    static_cast<void>(cao_core_settings_store(store, 1, {}, nullptr, nullptr));
}
} // namespace cao::settings_detail
