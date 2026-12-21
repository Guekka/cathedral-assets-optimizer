#include "profile.hpp"

#include "settings/rust_adapter.hpp"

#include <nlohmann/json.hpp>

namespace cao {
[[nodiscard]] auto Profile::make_base(Game game) -> Profile
{
    const auto json = settings_detail::rust_profile_json(settings_detail::RustJsonRequest::DefaultProfile,
                                                         static_cast<std::uint8_t>(game));
    return nlohmann::json::parse(json).get<Profile>();
}
} // namespace cao
