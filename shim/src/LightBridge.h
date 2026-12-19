// SPDX-License-Identifier: GPL-2.0-or-later
#pragma once

#include <atomic>
#include <mutex>
#include <string>

#include <nlohmann/json.hpp>

#include "RGBControllerInterface.h"

namespace ha_plugin
{
constexpr int MODE_DIRECT = 0;
constexpr int MODE_OFF    = 1;

/// Per-light bridge between an OpenRGB virtual controller and the Rust FFI.
///
/// OpenRGB invokes the update callbacks on controller worker threads. The
/// callbacks only read the controller state and enqueue FFI work; they never
/// perform network I/O.
class LightBridge
{
public:
    LightBridge(std::string entity_id, std::string name);

    void SetController(RGBControllerInterface* controller);
    RGBControllerInterface* GetController() const;

    const std::string& EntityId() const
    {
        return entity_id;
    }

    /// Applies a Home Assistant state snapshot to the controller. Called from
    /// the plugin's Qt timer thread.
    void ApplyHomeAssistantState(const nlohmann::json& light);

    static void DeviceUpdateLEDs(void* object);
    static void DeviceUpdateZoneLEDs(void* object, int zone);
    static void DeviceUpdateSingleLED(void* object, int led);
    static void DeviceUpdateMode(void* object);
    static void DeviceUpdateZoneMode(void* object, int zone);
    static void DeviceSaveMode(void* object);
    static void DeviceConfigureZone(void* object, int zone);

private:
    void PushCurrentState();

    std::string entity_id;
    std::string name;
    std::atomic<RGBControllerInterface*> controller;

    std::mutex readback_mutex;
    std::string last_state;
    int last_rgb;
    int last_brightness;
};
} // namespace ha_plugin
