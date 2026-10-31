#!/bin/sh
# Compiles the Vulkan backend's GLSL shaders to SPIR-V (Vulkan 1.0). The
# .spv outputs are committed so normal builds don't need glslc; rerun this
# after editing a shader (`cargo test --features vulkan` checks that the
# committed binaries match the sources when glslc is installed).
# Requires glslc (Debian package: glslc); spirv-val (spirv-tools) is used
# when available.
set -eu
cd "$(dirname "$0")/.."
dir=src/core/backend/vulkan/shaders
for src in "$dir"/*.vert "$dir"/*.frag; do
  out="$src.spv"
  glslc --target-env=vulkan1.0 -o "$out" "$src"
  if command -v spirv-val >/dev/null 2>&1; then
    spirv-val --target-env vulkan1.0 "$out"
  fi
  echo "$out"
done
