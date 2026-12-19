// SPDX-License-Identifier: GPL-2.0-or-later
#pragma once

#include <functional>

#include <QString>
#include <QWidget>

class QLabel;
class QLineEdit;
class QPushButton;

namespace ha_plugin
{
class ConfigWidget : public QWidget
{
public:
    explicit ConfigWidget(QWidget* parent = nullptr);

    void SetValues(const QString& url, const QString& token);
    QString Url() const;
    QString Token() const;

    void SetConnectHandler(std::function<void(const QString&, const QString&)> handler);
    void SetStatus(const QString& text, bool error);

private:
    QLineEdit* url_edit;
    QLineEdit* token_edit;
    QPushButton* connect_button;
    QLabel* status_label;
    std::function<void(const QString&, const QString&)> connect_handler;
};
} // namespace ha_plugin
