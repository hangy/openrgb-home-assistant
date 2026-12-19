#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Fails fast when the vendored OpenRGB SDK or the plugin metadata no longer
# targets OpenRGB Plugin API version 5.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK="$ROOT/sdk/openrgb"
EXPECTED_API=5
EXPECTED_COMMIT="$(tr -d '[:space:]' < "$SDK/OPENRGB_COMMIT")"

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

header_api="$(
    sed -n 's/^#define[[:space:]]\+OPENRGB_PLUGIN_API_VERSION[[:space:]]\+\([0-9]\+\).*/\1/p' \
        "$SDK/OpenRGBPluginInterface.h" | head -n 1
)"
[[ -n "$header_api" ]] || fail "OPENRGB_PLUGIN_API_VERSION not found in sdk/openrgb/OpenRGBPluginInterface.h"
[[ "$header_api" == "$EXPECTED_API" ]] || fail \
    "OpenRGB Plugin API mismatch: SDK header says $header_api, this plugin targets $EXPECTED_API (OpenRGB 1.0.x)."

metadata_api="$(
    sed -n 's/.*"OpenRGBPluginAPIVersion"[[:space:]]*:[[:space:]]*\([0-9]\+\).*/\1/p' \
        "$ROOT/shim/src/metadata.json" | head -n 1
)"
[[ -n "$metadata_api" ]] || fail "OpenRGBPluginAPIVersion not found in shim/src/metadata.json"
[[ "$metadata_api" == "$EXPECTED_API" ]] || fail \
    "OpenRGB Plugin API mismatch: metadata.json says $metadata_api, expected $EXPECTED_API."

[[ "${#EXPECTED_COMMIT}" -eq 40 ]] || fail \
    "sdk/openrgb/OPENRGB_COMMIT does not contain a full 40-character commit hash."

if [[ "${1:-}" == "--verify-upstream" ]]; then
    command -v curl >/dev/null || fail "curl is required for --verify-upstream"
    TMP="$(mktemp -d)"
    trap 'rm -rf "$TMP"' EXIT

    check_file() {
        local local_path="$1"
        local upstream_path="$2"
        curl -fsSL \
            "https://raw.githubusercontent.com/CalcProgrammer1/OpenRGB/${EXPECTED_COMMIT}/${upstream_path}" \
            -o "$TMP/upstream" || fail "could not download ${upstream_path} at ${EXPECTED_COMMIT}"
        cmp -s "$SDK/$local_path" "$TMP/upstream" || fail \
            "sdk/openrgb/$local_path differs from OpenRGB ${EXPECTED_COMMIT} (${upstream_path})"
    }

    check_file "OpenRGBPluginInterface.h" "OpenRGBPluginInterface.h"
    check_file "RGBControllerInterface.h" "RGBController/RGBControllerInterface.h"
    check_file "filesystem.h" "filesystem.h"
    check_file "nlohmann/json.hpp" "dependencies/json/nlohmann/json.hpp"
fi

echo "OpenRGB SDK check passed: Plugin API ${EXPECTED_API}, OpenRGB ${EXPECTED_COMMIT}."
