/* Copyright (C) 2020 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "ProfilesManagerWindow.hpp"

#include "settings/json.hpp"
#include "settings/rust_adapter.hpp"
#include "settings/settings.hpp"
#include "ui_ProfilesManagerWindow.h"
#include "utils/utils.hpp"

#include <QFileDialog>
#include <QInputDialog>
#include <QMessageBox>

#include <filesystem>

namespace cao {
ProfilesManagerWindow::ProfilesManagerWindow(Settings &profiles, QWidget *parent)
    : QDialog(parent)
    , profiles_(profiles)
    , ui_(std::make_unique<Ui::ProfilesManagerWindow>())
{
    ui_->setupUi(this);

    auto &games = *ui_->games;
    set_data(games, "Morrowind", Game::TES3);
    set_data(games, "Oblivion", Game::TES4);
    set_data(games, "Skyrim LE (2011)", Game::SLE);
    set_data(games, "Skyrim SE (2016)", Game::SSE);
    set_data(games, "Fallout New Vegas", Game::FNV);
    set_data(games, "Fallout 4 NG", Game::FO4);
    set_data(games, "Starfield", Game::Starfield);

    connect(ui_->games, &QComboBox::currentIndexChanged, this, [this] {
        auto profile        = profiles_.current_profile();
        profile.target_game = ui_->games->currentData().value<Game>();
        profiles_.replace_current_profile(std::move(profile));
    });

    connect(ui_->profiles, &QComboBox::currentTextChanged, this, [this](const QString &text) {
        bool success = profiles_.set_current_profile(to_u8string(text));
        show_message_box_on_failure(success);
        success = select_data(*ui_->games, profiles_.current_profile().target_game);
        show_message_box_on_failure(success);
    });

    connect(ui_->newPushButton, &QPushButton::pressed, this, &ProfilesManagerWindow::create_profile);

    connect(ui_->removePushButton,
            &QPushButton::pressed,
            this,
            &ProfilesManagerWindow::delete_current_profile);

    connect(ui_->importPushButton, &QPushButton::pressed, this, &ProfilesManagerWindow::import_profile);
    connect(ui_->exportPushButton,
            &QPushButton::pressed,
            this,
            &ProfilesManagerWindow::export_selected_profile);

    update_profiles(*ui_->profiles);
    const bool success = select_data(*ui_->games, profiles_.current_profile().target_game);

    if (!success)
    {
        QMessageBox::critical(this,
                              tr("Error"),
                              tr("Failure during loading of settings. Please restart the application. If the "
                                 "issue persists, delete your settings folder and try again"));
    }
}

ProfilesManagerWindow::~ProfilesManagerWindow() = default;

void ProfilesManagerWindow::update_profiles(QComboBox &box)
{
    box.clear();

    auto profiles = QStringList{};
    for (const auto &profile : profiles_.list_profiles())
        profiles.push_back(QString::fromUtf8(profile.data(), profile.size()));

    box.addItems(profiles);
    const bool success = select_text(box, to_qstring(profiles_.current_profile_name()));
    show_message_box_on_failure(success);
}

void ProfilesManagerWindow::create_profile()
{
    bool ok = false;
    const QString &text
        = QInputDialog::getText(this, tr("New profile"), tr("Name:"), QLineEdit::Normal, "", &ok);
    if (!ok || text.isEmpty())
        return;

    // Choosing base profile

    QStringList profiles_list;
    const auto &profiles_box = ui_->profiles;
    for (int i = 0; i < profiles_box->count(); ++i)
        profiles_list.push_back(profiles_box->itemText(i));

    const QString base_profile_text = QInputDialog::getItem(this,
                                                            tr("Base profile"),
                                                            tr("Which profile do you want to use as a base?"),
                                                            profiles_list,
                                                            profiles_box->currentIndex(),
                                                            false,
                                                            &ok);

    if (!ok)
        return;

    // should be safe to dereference, since we just checked that it exists
    auto base_profile = profiles_.get_profile(to_u8string(base_profile_text)).value();

    this->profiles_.create_profile(to_u8string(text), std::move(base_profile));
    const bool success = profiles_.set_current_profile(to_u8string(text));
    show_message_box_on_failure(success);
}

void ProfilesManagerWindow::delete_current_profile()
{
    const QString &current = ui_->profiles->currentText();
    const auto button      = QMessageBox::warning(
        this,
        tr("Remove profile"),
        tr("Are you sure you want to remove profile '%1'? This action cannot be undone").arg(current),
        QMessageBox::No | QMessageBox::Yes);

    if (button != QMessageBox::Yes)
        return;

    profiles_.remove(to_u8string(current));
    update_profiles(*ui_->profiles);
}

void ProfilesManagerWindow::import_profile()
{
    const auto raw_path = QFileDialog::getOpenFileName(this,
                                                       tr("Import profile"),
                                                       QString(),
                                                       tr("Profiles (*.json)"));

    const auto path = std::filesystem::path(to_u8string(raw_path));

    auto profile = Profile{};
    auto loaded  = false;
    if (const auto persisted = json::read_text_from_file(path))
    {
        try
        {
            const auto normalized
                = settings_detail::rust_profile_json(settings_detail::RustJsonRequest::NormalizeProfile,
                                                     0,
                                                     *persisted);
            profile = nlohmann::json::parse(normalized).get<Profile>();
            loaded  = true;
        }
        catch (const std::exception &)
        {
        }
    }
    if (!loaded)
    {
        QMessageBox::critical(this, tr("Error"), tr("Failed to load profile"));
        return;
    }

    const auto name = path.filename().u8string();
    profiles_.create_profile(name, std::move(profile));
}

void ProfilesManagerWindow::export_selected_profile()
{
    const auto path = QFileDialog::getSaveFileName(this,
                                                   tr("Export profile"),
                                                   QString(),
                                                   tr("Profiles (*.json)"));
    if (path.isEmpty())
        return;

    const auto &current = ui_->profiles->currentText();
    const auto profile  = profiles_.get_profile(to_u8string(current)).value();

    try
    {
        const auto serialized = nlohmann::json(profile).dump();
        const auto normalized
            = settings_detail::rust_profile_json(settings_detail::RustJsonRequest::NormalizeProfile,
                                                 0,
                                                 serialized);
        if (json::save_to_file(nlohmann::json::parse(normalized), to_u8string(path)))
            return;
    }
    catch (const std::exception &)
    {
    }
    QMessageBox::critical(this, tr("Error"), tr("Failed to save profile"));
}
} // namespace cao
