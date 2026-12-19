# SPDX-License-Identifier: GPL-2.0-or-later
cmake_minimum_required(VERSION 3.21)

project(HomeAssistantOpenRGBPlugin
        VERSION 0.1.0
        DESCRIPTION "OpenRGB plugin exposing Home Assistant lights as virtual devices"
        LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 6.8 REQUIRED COMPONENTS Core Gui Widgets)
message(STATUS "Building against Qt ${Qt6_VERSION}")

set(HA_FFI_STATICLIB "" CACHE FILEPATH
    "Path to the ha-ffi static library (ha_ffi.lib on Windows, libha_ffi.a elsewhere)")

if(NOT HA_FFI_STATICLIB)
    message(FATAL_ERROR
        "HA_FFI_STATICLIB is required. Build crates/ha-ffi first and pass "
        "-DHA_FFI_STATICLIB=<path-to-static-library>.")
endif()

if(NOT EXISTS "${HA_FFI_STATICLIB}")
    message(FATAL_ERROR "HA_FFI_STATICLIB does not exist: ${HA_FFI_STATICLIB}")
endif()

add_library(HomeAssistantOpenRGBPlugin MODULE
    src/ConfigWidget.cpp
    src/ConfigWidget.h
    src/HomeAssistantPlugin.cpp
    src/HomeAssistantPlugin.h
    src/LightBridge.cpp
    src/LightBridge.h
    src/metadata.json
)

target_include_directories(HomeAssistantOpenRGBPlugin PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/src
    ${CMAKE_CURRENT_SOURCE_DIR}/include
    ${CMAKE_CURRENT_SOURCE_DIR}/../sdk/openrgb
)

target_link_libraries(HomeAssistantOpenRGBPlugin PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    "${HA_FFI_STATICLIB}"
)

if(WIN32)
    target_compile_definitions(HomeAssistantOpenRGBPlugin PRIVATE
        NOMINMAX
        WIN32_LEAN_AND_MEAN
        _CRT_SECURE_NO_WARNINGS
    )

    # Native libraries required by the Rust standard library and the
    # Windows TLS/network stack when ha-ffi is linked into this DLL.
    target_link_libraries(HomeAssistantOpenRGBPlugin PRIVATE
        ws2_32
        userenv
        advapi32
        bcrypt
        ntdll
        synchronization
        crypt32
        secur32
        ole32
        oleaut32
        shell32
        iphlpapi
        dbghelp
    )
elseif(UNIX AND NOT APPLE)
    # Native TLS uses OpenSSL outside Windows. These libraries are also
    # required by the Rust standard library when linking a staticlib into a
    # shared object. They are only used for local Linux smoke builds.
    find_package(OpenSSL REQUIRED)
    target_link_libraries(HomeAssistantOpenRGBPlugin PRIVATE
        OpenSSL::SSL
        OpenSSL::Crypto
        dl
        m
        pthread
    )
endif()

if(MSVC)
    target_compile_options(HomeAssistantOpenRGBPlugin PRIVATE /utf-8 /W4)
endif()

set_target_properties(HomeAssistantOpenRGBPlugin PROPERTIES
    PREFIX ""
    OUTPUT_NAME "HomeAssistantOpenRGBPlugin"
    LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/out"
    RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/out"
)
