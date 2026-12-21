#pragma once

#include <cstddef>
#include <cstdint>

extern "C"
{
    struct CaoCoreSlice
    {
        const std::uint8_t *data;
        std::size_t len;
    };

    struct CaoCoreSliceArray
    {
        const CaoCoreSlice *data;
        std::size_t len;
    };

    struct CaoCoreNativePath
    {
        const void *data;
        std::size_t len;
    };

    using CaoCoreStopRequested = std::uint8_t (*)(void *) noexcept;
    using CaoCoreFilesCounted  = void (*)(void *, std::size_t) noexcept;
    using CaoCoreFileProcessed = void (*)(void *, CaoCoreNativePath, std::size_t) noexcept;
    using CaoCoreJsonOutput    = void (*)(void *, CaoCoreSlice) noexcept;

    struct CaoCoreGuiCallbacks
    {
        void *context;
        CaoCoreStopRequested stop_requested;
        CaoCoreFilesCounted files_counted;
        CaoCoreFileProcessed file_processed;
    };

    auto cao_core_run_manager(CaoCoreNativePath input_path,
                              CaoCoreSlice settings_json,
                              const CaoCoreGuiCallbacks *callbacks) -> std::uint8_t;
    auto cao_core_profile_json(std::uint8_t request,
                               std::uint8_t target_game,
                               CaoCoreSlice input_json,
                               void *context,
                               CaoCoreJsonOutput output) -> std::uint8_t;
    auto cao_core_settings_store(void **store,
                                 std::uint8_t request,
                                 CaoCoreSlice input_json,
                                 void *context,
                                 CaoCoreJsonOutput output) -> std::uint8_t;
    auto cao_core_log_init() -> std::uint8_t;
    auto cao_core_log_message(std::uint8_t level,
                              CaoCoreSlice message,
                              CaoCoreSlice function,
                              std::uint32_t line) -> std::uint8_t;
    auto cao_core_cli_prepare(CaoCoreSliceArray arguments, void **plan) -> std::uint8_t;
    auto cao_core_cli_run(void *plan,
                          const CaoCoreGuiCallbacks *callbacks,
                          void *output_context,
                          CaoCoreJsonOutput output) -> std::uint8_t;
    void cao_core_cli_drop(void *plan);
}
