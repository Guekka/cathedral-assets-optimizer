/* Copyright (C) 2020 G'k
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#include "PatternsManagerWindow.hpp"

#include "ui_PatternsManagerWindow.h"
#include "utils/utils.hpp"

#include <QInputDialog>
#include <QMessageBox>
#include <QSignalBlocker>

namespace cao {
PatternItem::PatternItem(const PerFileSettings &pfs, QListWidget *parent)
    : QListWidgetItem(to_qstring(pfs.pattern.text()), parent, UserType)
    , previous_text_(pfs.pattern.text())
{
    setFlags(Qt::ItemIsSelectable | Qt::ItemIsEditable | Qt::ItemIsDragEnabled | Qt::ItemIsEnabled);

    // Distinguish regex patterns somehow.
    if (pfs.pattern.type() == Pattern::Type::Regex)
    {
        auto f = font();
        f.setBold(true);
        setFont(f);
    }
}

auto PatternItem::update_text() -> std::u8string
{
    auto old       = std::move(previous_text_);
    previous_text_ = to_u8string(text());
    return old;
}

void PatternItem::restore_text(std::u8string text)
{
    previous_text_ = std::move(text);
}

PatternsManagerWindow::PatternsManagerWindow(Settings &settings, QWidget *parent)
    : QDialog(parent)
    , ui_(std::make_unique<Ui::PatternsManagerWindow>())
    , settings_(settings)
{
    ui_->setupUi(this);
    ui_->removePushButton->setEnabled(false);

    connect(ui_->patterns, &QListWidget::currentRowChanged, this, [&](auto current) {
        if (current > -1)
            ui_->removePushButton->setEnabled(true);
        else
            ui_->removePushButton->setEnabled(false);
    });
    connect(ui_->patterns, &QListWidget::itemChanged, this, &PatternsManagerWindow::update_pattern);
    connect(ui_->patterns->model(),
            &QAbstractItemModel::rowsMoved,
            this,
            &PatternsManagerWindow::move_pattern);
    connect(ui_->newPushButton, &QPushButton::pressed, this, &PatternsManagerWindow::create_pattern);
    connect(ui_->removePushButton,
            &QPushButton::pressed,
            this,
            &PatternsManagerWindow::delete_current_pattern);

    update_patterns(*ui_->patterns);
}

PatternsManagerWindow::~PatternsManagerWindow() = default;

void PatternsManagerWindow::update_patterns(QListWidget &list)
{
    // Clear current item first to fix an issue with currentRowChanged signal.
    list.setCurrentItem(nullptr);
    list.clear();
    const auto per_file_settings = settings_.current_profile().per_file_settings();
    for (const PerFileSettings *pfs : per_file_settings)
    {
        if (pfs->pattern.text() == k_default_pattern.text())
            continue;

        list.addItem(new PatternItem(*pfs));
    }
}

void PatternsManagerWindow::update_pattern(QListWidgetItem *item)
{
    auto *pattern_item     = static_cast<PatternItem *>(item);
    const auto old_pattern = pattern_item->update_text();
    const auto new_pattern = to_u8string(item->text());

    try
    {
        if (!settings_.rename_current_per_file_settings(old_pattern, new_pattern))
        {
            const QSignalBlocker blocker(ui_->patterns);
            item->setText(to_qstring(old_pattern));
            pattern_item->restore_text(old_pattern);
            return;
        }
    }
    catch (const std::exception &error)
    {
        QMessageBox::warning(this, tr("Invalid pattern"), QString::fromUtf8(error.what()));
        const QSignalBlocker blocker(ui_->patterns);
        item->setText(to_qstring(old_pattern));
        pattern_item->restore_text(old_pattern);
        return;
    }

    if (settings_.gui.selected_pattern == old_pattern && old_pattern != new_pattern)
        settings_.gui.selected_pattern = new_pattern;
}

void PatternsManagerWindow::move_pattern(
    const QModelIndex, int source_row, int, const QModelIndex, int destination_row)
{
    static_cast<void>(settings_.move_current_per_file_settings(source_row, destination_row));
    update_patterns(*ui_->patterns);
}

void PatternsManagerWindow::create_pattern()
{
    bool ok = false;
    const QString &pat_name
        = QInputDialog::getText(this, tr("New Pattern"), tr("Name:"), QLineEdit::Normal, "", &ok);
    if (!ok || pat_name.isEmpty())
        return;

    const auto new_pfs_name = to_u8string(pat_name);

    // Check whether such pattern already exists.
    const auto all_pfs = settings_.current_profile().per_file_settings();
    const auto found   = std::ranges::find(all_pfs, new_pfs_name, [](const PerFileSettings *pfs) {
        return pfs->pattern.text();
    });

    if (found != all_pfs.end())
        return;

    //Choosing Pattern type

    QStringList type_list{"Glob", "Regex"};
    const QString type_str = QInputDialog::getItem(this,
                                                   tr("Pattern type"),
                                                   tr("What kind of a pattern would you like to create?"),
                                                   type_list,
                                                   0,
                                                   false,
                                                   &ok);
    if (!ok)
        return;

    Pattern::Type pattern_type;
    if (type_str == "Glob")
        pattern_type = Pattern::Type::Wildcard;
    else if (type_str == "Regex")
        pattern_type = Pattern::Type::Regex;
    else
        return;

    //Choosing base Pattern

    QStringList patterns_list;
    for (auto pfs : all_pfs)
        patterns_list.push_back(to_qstring(pfs->pattern.text()));

    const auto &patterns = ui_->patterns;

    const QString base_pfs_qs = QInputDialog::getItem(this,
                                                      tr("Base pattern"),
                                                      tr("Which pattern do you want to use as a base?"),
                                                      patterns_list,
                                                      patterns->currentRow(),
                                                      false,
                                                      &ok);

    if (!ok)
        return;

    const auto base_pfs = to_u8string(base_pfs_qs);

    PerFileSettings new_pfs = **std::ranges::find(all_pfs, base_pfs, [](const PerFileSettings *pfs) {
        return pfs->pattern.text();
    });

    new_pfs.pattern = Pattern{new_pfs_name, pattern_type};

    settings_.prepend_current_per_file_settings(std::move(new_pfs));
    update_patterns(*ui_->patterns);
}

void PatternsManagerWindow::delete_current_pattern()
{
    const QString current = ui_->patterns->currentItem()->text();

    // Ensure user cannot delete default pattern to avoid issues.
    if (to_u8string(current) == k_default_pattern.text())
        return;

    const auto button = QMessageBox::warning(
        this,
        tr("Remove Pattern"),
        tr("Are you sure you want to remove Pattern '%1'? This action cannot be undone").arg(current),
        QMessageBox::No | QMessageBox::Yes);

    if (button != QMessageBox::Yes)
        return;

    // Ensure that the current selected pattern is correct to avoid crashes.
    if (current_per_file_settings(settings_).pattern.text() == to_u8string(current))
        settings_.gui.selected_pattern = k_default_pattern.text();

    static_cast<void>(settings_.remove_current_per_file_settings(to_u8string(current)));
    update_patterns(*ui_->patterns);
}

} // namespace cao
