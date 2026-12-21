/* Copyright (C) 2020 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "AdvancedBSAModule.hpp"

#include "ui_AdvancedBSAModule.h"
#include "utils/utils.hpp"

#include <QButtonGroup>

namespace cao {
AdvancedBSAModule::AdvancedBSAModule(QWidget *parent)
    : IWindowModule(parent)
    , ui_(std::make_unique<Ui::AdvancedBSAModule>())
{
    ui_->setupUi(this);
}

AdvancedBSAModule::~AdvancedBSAModule() = default;

void AdvancedBSAModule::settings_to_ui(const Settings &settings)
{
    const auto &pfs = current_per_file_settings(settings);
    ui_->packFile->setChecked(pfs.pack);
}

void AdvancedBSAModule::ui_to_settings(Settings &settings) const
{
    auto pfs = current_per_file_settings(settings);
    pfs.pack = ui_->packFile->isChecked();
    static_cast<void>(settings.replace_current_per_file_settings(pfs.pattern.text(), std::move(pfs)));
}

auto AdvancedBSAModule::is_supported_game(Game game) const noexcept -> bool
{
    switch (game)
    {
        case Game::TES3:
        case Game::TES4:
        case Game::SLE:
        case Game::SSE:
        case Game::FNV:
        case Game::FO4:
        case Game::Starfield: return true;
        case Game::Custom: return false;
    }
    return false;
}

auto AdvancedBSAModule::name() const noexcept -> QString
{
    return QObject::tr("BSA (Patterns)");
}

} // namespace cao
