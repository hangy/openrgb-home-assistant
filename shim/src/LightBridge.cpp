// SPDX-License-Identifier: GPL-2.0-or-later
#include "LightBridge.h"

#include <algorithm>
#include <utility>

#include "ha_ffi.h"

namespace ha_plugin
{
LightBridge::LightBridge(std::string entity_id, std::string name)
    : entity_id(std::move(entity_id)),
      name(std::move(name)),
      controller(nullptr),
      last_rgb(-1),
      last_brightness(-1)
{
}

void LightBridge::SetController(RGBControllerInterface* new_controller)
{
    controller.store(new_controller, std::memory_order_release);
}

RGBControllerInterface* LightBridge::GetController() const
{
    return controller.load(std::memory_order_acquire);
}

void LightBridge::ApplyHomeAssistantState(const nlohmann::json& light)
{
    RGBControllerInterface* rgb_controller = GetController();
    if(rgb_controller == nullptr)
    {
        return;
    }

    const std::string state = light.value("state", std::string("unknown"));

    int brightness = -1;
    if(light.contains("brightness") && light["brightness"].is_number())
    {
        brightness = std::clamp(light["brightness"].get<int>(), 0, 255);
    }
    else if(state == "on")
    {
        brightness = 255;
    }

    int rgb = -1;
    if(light.contains("rgb") && light["rgb"].is_array()
       && light["rgb"].size() >= 3)
    {
        const int red   = std::clamp(light["rgb"][0].get<int>(), 0, 255);
        const int green = std::clamp(light["rgb"][1].get<int>(), 0, 255);
        const int blue  = std::clamp(light["rgb"][2].get<int>(), 0, 255);
        rgb = static_cast<int>(ToRGBColor(red, green, blue));
    }

    if(state == "off" || state == "unavailable")
    {
        rgb        = 0;
        brightness = 0;
    }

    {
        std::lock_guard<std::mutex> lock(readback_mutex);
        if(state == last_state && rgb == last_rgb
           && brightness == last_brightness)
        {
            return;
        }
        last_state      = state;
        last_rgb        = rgb;
        last_brightness = brightness;
    }

    if(rgb >= 0)
    {
        rgb_controller->SetColor(0, static_cast<RGBColor>(rgb));
    }
    if(brightness >= 0)
    {
        rgb_controller->SetModeBrightness(
            static_cast<unsigned int>(MODE_DIRECT),
            static_cast<unsigned int>(brightness));
    }

    // Notify OpenRGB's own views/SDK clients. UPDATEMODE refreshes both the
    // colour buffer and the brightness controls. This does not invoke the
    // device update callbacks, so it cannot create a feedback loop back to HA.
    rgb_controller->SignalUpdate(RGBCONTROLLER_UPDATE_REASON_UPDATEMODE);
}

void LightBridge::PushCurrentState()
{
    RGBControllerInterface* rgb_controller = GetController();
    if(rgb_controller == nullptr)
    {
        return;
    }

    const int active_mode = rgb_controller->GetActiveMode();
    if(active_mode == MODE_OFF)
    {
        ha_set_rgb(entity_id.c_str(), 0, 0, 0);
        ha_set_brightness(entity_id.c_str(), 0);
        return;
    }

    const RGBColor color = rgb_controller->GetColor(0);
    const int mode_index = active_mode >= 0 ? active_mode : MODE_DIRECT;
    const unsigned int brightness = rgb_controller->GetModeBrightness(
        static_cast<unsigned int>(mode_index));

    ha_set_rgb(
        entity_id.c_str(),
        static_cast<unsigned char>(RGBGetRValue(color)),
        static_cast<unsigned char>(RGBGetGValue(color)),
        static_cast<unsigned char>(RGBGetBValue(color)));
    ha_set_brightness(
        entity_id.c_str(),
        static_cast<unsigned char>(std::min(brightness, 255u)));
}

void LightBridge::DeviceUpdateLEDs(void* object)
{
    static_cast<LightBridge*>(object)->PushCurrentState();
}

void LightBridge::DeviceUpdateZoneLEDs(void* object, int)
{
    static_cast<LightBridge*>(object)->PushCurrentState();
}

void LightBridge::DeviceUpdateSingleLED(void* object, int)
{
    static_cast<LightBridge*>(object)->PushCurrentState();
}

void LightBridge::DeviceUpdateMode(void* object)
{
    static_cast<LightBridge*>(object)->PushCurrentState();
}

void LightBridge::DeviceUpdateZoneMode(void* object, int)
{
    static_cast<LightBridge*>(object)->PushCurrentState();
}

void LightBridge::DeviceSaveMode(void* object)
{
    static_cast<LightBridge*>(object)->PushCurrentState();
}

void LightBridge::DeviceConfigureZone(void*, int)
{
    // A Home Assistant light has one fixed, whole-lamp zone.
}
} // namespace ha_plugin
