// SPDX-License-Identifier: GPL-2.0-or-later
#include "ConfigWidget.h"

#include <utility>

#include <QFormLayout>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QVBoxLayout>

namespace ha_plugin
{
ConfigWidget::ConfigWidget(QWidget* parent) : QWidget(parent)
{
    auto* layout = new QVBoxLayout(this);

    auto* intro = new QLabel(
        tr("Control Home Assistant light entities from OpenRGB. Each light is "
           "registered as a virtual LED strip."),
        this);
    intro->setWordWrap(true);
    layout->addWidget(intro);

    auto* form = new QFormLayout();

    url_edit = new QLineEdit(this);
    url_edit->setPlaceholderText("http://homeassistant.local:8123");
    form->addRow(tr("Home Assistant URL"), url_edit);

    token_edit = new QLineEdit(this);
    token_edit->setEchoMode(QLineEdit::Password);
    token_edit->setPlaceholderText(tr("Long-lived access token"));
    form->addRow(tr("Access token"), token_edit);

    layout->addLayout(form);

    auto* token_help = new QLabel(
        tr("Create a token in Home Assistant under Profile → Security → "
           "Long-lived access tokens."),
        this);
    token_help->setWordWrap(true);
    layout->addWidget(token_help);

    connect_button = new QPushButton(tr("Connect"), this);
    layout->addWidget(connect_button);

    status_label = new QLabel(tr("Not connected"), this);
    status_label->setWordWrap(true);
    layout->addWidget(status_label);

    layout->addStretch();

    connect(connect_button, &QPushButton::clicked, this, [this]() {
        if(connect_handler)
        {
            connect_handler(url_edit->text().trimmed(), token_edit->text().trimmed());
        }
    });
}

void ConfigWidget::SetValues(const QString& url, const QString& token)
{
    url_edit->setText(url);
    token_edit->setText(token);
}

QString ConfigWidget::Url() const
{
    return url_edit->text().trimmed();
}

QString ConfigWidget::Token() const
{
    return token_edit->text().trimmed();
}

void ConfigWidget::SetConnectHandler(
    std::function<void(const QString&, const QString&)> handler)
{
    connect_handler = std::move(handler);
}

void ConfigWidget::SetStatus(const QString& text, bool error)
{
    status_label->setText(text);
    status_label->setStyleSheet(error ? QStringLiteral("color: #c0392b;")
                                      : QString());
}
} // namespace ha_plugin
