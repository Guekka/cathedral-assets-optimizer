/* Copyright (C) 2019 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "gui/MainWindow.hpp"
#include "logger.hpp"
#include "rust_core_ffi.hpp"
#include "settings/settings.hpp"
#include "version.hpp"

#include <nlohmann/json.hpp>

#include <QApplication>
#include <QByteArray>
#include <QCoreApplication>
#include <QLibraryInfo>
#include <QMessageBox>
#include <QTranslator>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

void init()
{
    QCoreApplication::setApplicationName("Cathedral Assets Optimizer");
    QCoreApplication::setApplicationVersion(k_cao_version);
}

void init_translations()
{
    // Qt translations
    static QTranslator qt_translator;
    if (qt_translator.load(QLocale::system(),
                           "qtbase",
                           "_",
                           QLibraryInfo::path(QLibraryInfo::TranslationsPath)))
    {
        QCoreApplication::installTranslator(&qt_translator);
    }

    // CAO translations
    static QTranslator assets_opt_translator;
    if (qt_translator.load(QLocale::system(), "AssetsOpt", "_", "translations"))
    {
        QCoreApplication::installTranslator(&assets_opt_translator);
    }
}

void display_error(bool cli, const std::string &err)
{
    std::cerr << err << '\n' << std::flush;
    cao::log_message(cao::LogLevel::Fatal, err);
    if (!cli)
        QMessageBox::critical(nullptr, "Unknown error", QString::fromStdString(err));
}

namespace {
struct CliOutput
{
    std::string json;
    bool received{};
};

extern "C" void cli_output(void *context, const CaoCoreSlice bytes) noexcept
{
    if (context == nullptr || (bytes.data == nullptr && bytes.len != 0))
        return;
    try
    {
        auto &output = *static_cast<CliOutput *>(context);
        output.json.assign(reinterpret_cast<const char *>(bytes.data), bytes.len);
        output.received = true;
    }
    catch (...)
    {
    }
}

[[nodiscard]] auto run_rust_cli(void *plan, const CaoCoreGuiCallbacks *callbacks)
    -> std::optional<std::string>
{
    auto output       = CliOutput{};
    const auto called = cao_core_cli_run(plan, callbacks, &output, cli_output);
    if (called == 0 || !output.received)
        return "Rust CLI could not run the requested operation";

    try
    {
        const auto response = nlohmann::json::parse(output.json);
        if (response.contains("error"))
            return response.at("error").get<std::string>();
        if (!response.value("ok", false))
            return "Rust CLI returned an invalid response";
    }
    catch (const std::exception &error)
    {
        return std::string("Rust CLI returned invalid JSON: ") + error.what();
    }
    return std::nullopt;
}

[[nodiscard]] auto prepare_rust_cli(const QCoreApplication &app, void **plan) -> std::uint8_t
{
    const auto arguments = app.arguments();
    auto encoded         = std::vector<QByteArray>{};
    encoded.reserve(static_cast<std::size_t>(arguments.size()));
    for (const auto &argument : arguments)
        encoded.push_back(argument.toUtf8());

    auto slices = std::vector<CaoCoreSlice>{};
    slices.reserve(encoded.size());
    for (const auto &argument : encoded)
    {
        slices.push_back({reinterpret_cast<const std::uint8_t *>(argument.constData()),
                          static_cast<std::size_t>(argument.size())});
    }
    return cao_core_cli_prepare({slices.data(), slices.size()}, plan);
}
} // namespace

auto main(int argc, char *argv[]) -> int
{
    auto app = std::make_unique<QCoreApplication>(argc, argv);

    init();

    auto *raw_cli_plan     = static_cast<void *>(nullptr);
    const auto launch_mode = prepare_rust_cli(*app, &raw_cli_plan);
    auto cli_plan = std::unique_ptr<void, decltype(&cao_core_cli_drop)>(raw_cli_plan, cao_core_cli_drop);
    if (launch_mode > 2 || !cli_plan)
    {
        display_error(/*cli=*/true, "Rust CLI argument parsing failed");
        return 1;
    }
    if (launch_mode == 2)
    {
        if (const auto error = run_rust_cli(cli_plan.get(), nullptr))
            display_error(/*cli=*/true, *error);
        return 1;
    }

    const bool cli = launch_mode == 1;

    if (!cli)
    {
        cli_plan.reset();
        app.reset(); // Destroying the QCoreApplication before creating a QApplication is required
        app = std::make_unique<QApplication>(argc, argv);
    }

    init_translations();

    try
    {
        if (!cao::init_logging())
            throw std::runtime_error("Failed to initialize logging.");

        if (cli)
        {
            const auto callbacks = CaoCoreGuiCallbacks{
                .context        = nullptr,
                .stop_requested = nullptr,
                .files_counted  = nullptr,
                .file_processed = nullptr,
            };
            if (const auto error = run_rust_cli(cli_plan.get(), &callbacks))
            {
                display_error(/*cli=*/true, *error);
                return 1;
            }
        }
        else
        {
            auto settings = cao::load_settings();
            auto window   = cao::MainWindow{settings};
            window.show();
            return app->exec();
        }
    }
    catch (const std::exception &e)
    {
        display_error(cli, e.what());
        return 1;
    }

    return 0;
}
