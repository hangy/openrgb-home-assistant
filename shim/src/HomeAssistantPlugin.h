// SPDX-License-Identifier: GPL-2.0-or-later
#pragma once

#include <map>
#include <memory>
#include <string>

#include <QObject>
#include <QPointer>
#include <QString>
#include <QtPlugin>

#include "OpenRGBPluginInterface.h"

#if OPENRGB_PLUGIN_API_VERSION != 5
#error "This plugin targets OpenRGB Plugin API version 5 (OpenRGB 1.0.x). Update sdk/openrgb and the shim together."
#endif

#include "ConfigWidget.h"
#include "LightBridge.h"

class QTimer;

namespace ha_plugin
{
struct ControllerEntry
{
    std::unique_ptr<LightBridge> bridge;
    RGBControllerInterface* controller = nullptr;
    RGBController_Setup setup {};
    bool hidden = false;
};

class HomeAssistantPlugin : public QObject, public OpenRGBPluginInterface
{
    Q_OBJECT
    Q_PLUGIN_METADATA(IID OpenRGBPluginInterface_IID FILE "metadata.json")
    Q_INTERFACES(OpenRGBPluginInterface)

public:
    HomeAssistantPlugin();
    ~HomeAssistantPlugin() override;

    OpenRGBPluginInfo GetPluginInfo() override;
    unsigned int GetPluginAPIVersion() override;

    void Load(OpenRGBPluginAPIInterface* plugin_api_ptr) override;
    QWidget* GetWidget() override;
    QMenu* GetTrayMenu() override;
    void Unload() override;

    void OnProfileAboutToLoad() override;
    void OnProfileLoad(nlohmann::json profile_data) override;
    nlohmann::json OnProfileSave() override;
    unsigned char* OnSDKCommand(
        unsigned int pkt_id,
        unsigned char* pkt_data,
        unsigned int* pkt_size) override;

    void ProfileManagerUpdated(unsigned int update_reason) override;
    void ResourceManagerUpdated(unsigned int update_reason) override;
    void SettingsManagerUpdated(unsigned int update_reason) override;

private:
    void Shutdown();
    void LoadSettings();
    void SaveSettings(const QString& url, const QString& token);
    void ConnectToHomeAssistant(const QString& url, const QString& token);
    void Poll();
    void EnsureController(const nlohmann::json& light);
    void ClearControllers();

    OpenRGBPluginAPIInterface* api = nullptr;
    QPointer<ConfigWidget> config_widget;
    QTimer* poll_timer = nullptr;
    std::map<std::string, ControllerEntry> controllers;
    QString url;
    QString token;
};
} // namespace ha_plugin
