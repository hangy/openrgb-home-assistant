// SPDX-License-Identifier: GPL-2.0-or-later
#include "HomeAssistantPlugin.h"

#include <algorithm>
#include <chrono>
#include <set>
#include <thread>
#include <utility>

#include <QDebug>
#include <QImage>
#include <QMenu>
#include <QTimer>

#include "ha_ffi.h"

using namespace ha_plugin;

HomeAssistantPlugin::HomeAssistantPlugin() = default;

HomeAssistantPlugin::~HomeAssistantPlugin()
{
    Shutdown();
}

OpenRGBPluginInfo HomeAssistantPlugin::GetPluginInfo()
{
    OpenRGBPluginInfo info;

    info.Name        = "Home Assistant Lights";
    info.Description = "Exposes Home Assistant light entities as OpenRGB virtual devices.";
    info.Version     = "0.1.0";
    info.Commit      = "";
    info.URL         = "https://www.home-assistant.io/";
    info.Icon        = QImage();

    info.Location       = OPENRGB_PLUGIN_LOCATION_TOP;
    info.Label          = "Home Assistant";
    info.TabIconString  = "";
    info.TabIcon        = QImage();
    info.ProtocolVersion = OPENRGB_PLUGIN_API_VERSION;

    return info;
}

unsigned int HomeAssistantPlugin::GetPluginAPIVersion()
{
    return OPENRGB_PLUGIN_API_VERSION;
}

void HomeAssistantPlugin::Load(OpenRGBPluginAPIInterface* plugin_api_ptr)
{
    api = plugin_api_ptr;
    LoadSettings();

    if(config_widget.isNull())
    {
        config_widget = new ConfigWidget();
        config_widget->SetConnectHandler(
            [this](const QString& new_url, const QString& new_token) {
                SaveSettings(new_url, new_token);
                ConnectToHomeAssistant(new_url, new_token);
            });
    }
    config_widget->SetValues(url, token);

    if(!url.isEmpty() && !token.isEmpty())
    {
        ConnectToHomeAssistant(url, token);
    }
    else
    {
        config_widget->SetStatus(
            tr("Enter the Home Assistant URL and a long-lived token."), false);
    }

    poll_timer = new QTimer(this);
    poll_timer->setInterval(500);
    connect(poll_timer, &QTimer::timeout, this, [this]() { Poll(); });
    poll_timer->start();
}

QWidget* HomeAssistantPlugin::GetWidget()
{
    return config_widget.data();
}

QMenu* HomeAssistantPlugin::GetTrayMenu()
{
    return nullptr;
}

void HomeAssistantPlugin::Unload()
{
    Shutdown();
}

void HomeAssistantPlugin::OnProfileAboutToLoad()
{
}

void HomeAssistantPlugin::OnProfileLoad(nlohmann::json)
{
}

nlohmann::json HomeAssistantPlugin::OnProfileSave()
{
    return nlohmann::json::object();
}

unsigned char* HomeAssistantPlugin::OnSDKCommand(
    unsigned int,
    unsigned char*,
    unsigned int*)
{
    return nullptr;
}

void HomeAssistantPlugin::ProfileManagerUpdated(unsigned int)
{
}

void HomeAssistantPlugin::ResourceManagerUpdated(unsigned int)
{
}

void HomeAssistantPlugin::SettingsManagerUpdated(unsigned int)
{
}

void HomeAssistantPlugin::Shutdown()
{
    if(poll_timer != nullptr)
    {
        poll_timer->stop();
        delete poll_timer;
        poll_timer = nullptr;
    }

    if(!config_widget.isNull())
    {
        config_widget->SetConnectHandler({});
    }

    ClearControllers();
    ha_disconnect();
    api = nullptr;
}

void HomeAssistantPlugin::LoadSettings()
{
    if(api == nullptr)
    {
        return;
    }

    const nlohmann::json settings = api->GetSettings("HomeAssistant");
    if(!settings.is_object())
    {
        return;
    }

    url = QString::fromStdString(settings.value("url", std::string()));
    token = QString::fromStdString(settings.value("token", std::string()));
}

void HomeAssistantPlugin::SaveSettings(const QString& new_url, const QString& new_token)
{
    url = new_url.trimmed();
    token = new_token.trimmed();

    if(api == nullptr)
    {
        return;
    }

    nlohmann::json settings;
    settings["url"] = url.toStdString();
    settings["token"] = token.toStdString();
    api->SetSettings("HomeAssistant", settings);
    api->SaveSettings();
}

void HomeAssistantPlugin::ConnectToHomeAssistant(
    const QString& new_url,
    const QString& new_token)
{
    url = new_url.trimmed();
    token = new_token.trimmed();

    if(!config_widget.isNull())
    {
        config_widget->SetValues(url, token);
    }

    if(url.isEmpty() || token.isEmpty())
    {
        if(!config_widget.isNull())
        {
            config_widget->SetStatus(
                tr("A Home Assistant URL and access token are required."), true);
        }
        return;
    }

    const QByteArray url_utf8 = url.toUtf8();
    const QByteArray token_utf8 = token.toUtf8();

    if(ha_connect(url_utf8.constData(), token_utf8.constData()) != 0)
    {
        if(!config_widget.isNull())
        {
            config_widget->SetStatus(tr("Could not start the Home Assistant client."), true);
        }
        return;
    }

    if(!config_widget.isNull())
    {
        config_widget->SetStatus(tr("Connecting to Home Assistant…"), false);
    }
}

void HomeAssistantPlugin::Poll()
{
    if(api == nullptr)
    {
        return;
    }

    const char* raw_json = ha_poll_states();
    if(raw_json == nullptr)
    {
        return;
    }

    const nlohmann::json snapshot =
        nlohmann::json::parse(raw_json, nullptr, false);
    if(snapshot.is_discarded() || !snapshot.is_object())
    {
        return;
    }

    const bool connected = snapshot.value("connected", false);
    QString error;
    if(snapshot.contains("error") && snapshot["error"].is_string())
    {
        error = QString::fromStdString(snapshot["error"].get<std::string>());
    }

    if(!config_widget.isNull())
    {
        if(connected)
        {
            config_widget->SetStatus(tr("Connected"), false);
        }
        else if(!error.isEmpty())
        {
            config_widget->SetStatus(error, true);
        }
        else
        {
            config_widget->SetStatus(tr("Not connected"), false);
        }
    }

    if(!connected)
    {
        return;
    }

    std::set<std::string> present_lights;

    if(snapshot.contains("lights") && snapshot["lights"].is_array())
    {
        for(const nlohmann::json& light : snapshot["lights"])
        {
            if(!light.is_object())
            {
                continue;
            }
            const std::string entity_id = light.value("entity_id", std::string());
            if(entity_id.empty())
            {
                continue;
            }

            present_lights.insert(entity_id);
            EnsureController(light);

            const auto entry = controllers.find(entity_id);
            if(entry != controllers.end() && entry->second.bridge)
            {
                entry->second.bridge->ApplyHomeAssistantState(light);
            }
        }
    }

    // OpenRGB 1.0 does not remove a virtual controller's device page when the
    // controller disappears. Hide stale lights instead of deleting their
    // controllers; they are retired together when the plugin unloads.
    for(auto& entry : controllers)
    {
        const bool present = present_lights.count(entry.first) != 0;
        if(entry.second.controller == nullptr || entry.second.hidden == !present)
        {
            continue;
        }

        entry.second.hidden = !present;
        entry.second.controller->SetHidden(!present);
    }
}

void HomeAssistantPlugin::EnsureController(const nlohmann::json& light)
{
    if(api == nullptr)
    {
        return;
    }

    const std::string entity_id = light.value("entity_id", std::string());
    if(entity_id.empty() || controllers.count(entity_id) != 0)
    {
        return;
    }

    const std::string name = light.value("name", entity_id);
    auto bridge = std::make_unique<LightBridge>(entity_id, name);

    RGBController_Setup setup;
    setup.name          = name;
    setup.vendor        = "Home Assistant";
    setup.description   = "Home Assistant light " + entity_id;
    setup.location      = "Home Assistant";
    setup.serial        = entity_id;
    setup.version       = "";
    setup.configuration = "";
    setup.type          = DEVICE_TYPE_LEDSTRIP;
    setup.flags         = 0;
    setup.active_mode   = MODE_DIRECT;

    mode direct;
    direct.name           = "Direct";
    direct.value          = MODE_DIRECT;
    direct.flags          = MODE_FLAG_HAS_PER_LED_COLOR | MODE_FLAG_HAS_BRIGHTNESS
                            | MODE_FLAG_AUTOMATIC_SAVE;
    direct.brightness_min = 0;
    direct.brightness_max = 255;
    direct.brightness     = 255;
    direct.color_mode     = MODE_COLORS_PER_LED;
    setup.modes.push_back(direct);

    mode off;
    off.name       = "Off";
    off.value      = MODE_OFF;
    off.flags      = MODE_FLAG_AUTOMATIC_SAVE;
    off.color_mode = MODE_COLORS_NONE;
    setup.modes.push_back(off);

    zone light_zone;
    light_zone.name       = name;
    light_zone.type       = ZONE_TYPE_SINGLE;
    light_zone.leds_count = 1;
    light_zone.leds_min   = 1;
    light_zone.leds_max   = 1;
    setup.zones.push_back(light_zone);

    led light_led;
    light_led.name = name;
    setup.leds.push_back(light_led);

    setup.object_ptr      = bridge.get();
    setup.DeviceUpdateLEDs = &LightBridge::DeviceUpdateLEDs;
    setup.DeviceUpdateZoneLEDs = &LightBridge::DeviceUpdateZoneLEDs;
    setup.DeviceUpdateSingleLED = &LightBridge::DeviceUpdateSingleLED;
    setup.DeviceUpdateMode = &LightBridge::DeviceUpdateMode;
    setup.DeviceUpdateZoneMode = &LightBridge::DeviceUpdateZoneMode;
    setup.DeviceSaveMode = &LightBridge::DeviceSaveMode;
    setup.DeviceConfigureZone = &LightBridge::DeviceConfigureZone;

    RGBControllerInterface* controller = api->CreateVirtualRGBController(&setup);
    if(controller == nullptr)
    {
        qWarning() << "[HomeAssistant] Could not create a virtual controller for"
                   << QString::fromStdString(entity_id);
        return;
    }

    bridge->SetController(controller);
    api->RegisterVirtualRGBControllerInThread(controller);

    ControllerEntry entry;
    entry.bridge = std::move(bridge);
    entry.controller = controller;
    entry.setup = setup;
    controllers.emplace(entity_id, std::move(entry));
}

void HomeAssistantPlugin::ClearControllers()
{
    for(auto& entry : controllers)
    {
        RGBControllerInterface* controller = entry.second.controller;
        if(controller == nullptr || api == nullptr)
        {
            continue;
        }

        // RegisterVirtualRGBControllerInThread uses a detached OpenRGB
        // thread. Give it a bounded chance to publish the controller before
        // unregistering and deleting it. In normal operation this completes
        // in a few milliseconds.
        bool registered = false;
        for(int attempt = 0; attempt < 200 && !registered; ++attempt)
        {
            const std::vector<RGBControllerInterface*> list = api->GetRGBControllers();
            registered = std::find(list.begin(), list.end(), controller) != list.end();
            if(!registered)
            {
                std::this_thread::sleep_for(std::chrono::milliseconds(10));
            }
        }

        if(!registered)
        {
            qWarning() << "[HomeAssistant] Controller was not registered in time;"
                       << "cleaning it up anyway.";
        }

        // Neutralize the plugin-side callbacks first. The controller object
        // itself is intentionally left alive: OpenRGB 1.0 keeps its device
        // page until the application exits, and that page calls back into the
        // controller during teardown. Deleting it here is a use-after-free.
        RGBController_Setup neutral = entry.second.setup;
        neutral.object_ptr = nullptr;
        neutral.DeviceConfigureZone = nullptr;
        neutral.DeviceUpdateLEDs = nullptr;
        neutral.DeviceUpdateZoneLEDs = nullptr;
        neutral.DeviceUpdateSingleLED = nullptr;
        neutral.DeviceUpdateMode = nullptr;
        neutral.DeviceSaveMode = nullptr;
        neutral.DeviceUpdateZoneMode = nullptr;
        neutral.DeviceUpdateDeviceSpecificConfiguration = nullptr;
        neutral.DeviceUpdateDeviceSpecificZoneConfiguration = nullptr;

        api->UpdateVirtualRGBController(controller, &neutral);
        api->UnregisterVirtualRGBController(controller);

        // Let a callback that was already in flight return before the plugin
        // library is unloaded.
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
    }

    controllers.clear();
}
