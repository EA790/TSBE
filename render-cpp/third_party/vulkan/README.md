# Vendored Vulkan headers

`vulkan_core.h` is the unmodified Khronos Vulkan header for **Vulkan 1.3.281**
(`VK_HEADER_VERSION 281`), taken from the `v1.3.281` tag of
[Vulkan-Headers](https://github.com/KhronosGroup/Vulkan-Headers).

| | |
|---|---|
| Source | `https://raw.githubusercontent.com/KhronosGroup/Vulkan-Headers/v1.3.281/include/vulkan/vulkan_core.h` |
| Version | 1.3.281 |
| SHA-256 | `ac75ebf921dd2a212c7394b953387d2af67f693167ed5de9b91833be4aa3d4e1` |
| License | Apache-2.0 OR MIT (Khronos) |

## Why a copy lives in the tree

The renderer must build on a machine with no Vulkan SDK: the CI image, the
perftest host and the Android cross-build all lack `/usr/include/vulkan`. The
loader itself is opened with `dlopen("libvulkan.so.1")` and every entry point is
resolved by name, so the only thing needed at compile time is the type and
constant definitions.

Vendoring the official header rather than re-declaring structs by hand is
deliberate. A hand-written `VkImageCreateInfo` with one field out of order
compiles cleanly and then corrupts memory on a driver; the real header makes
that class of bug impossible and keeps enum values authoritative.

It is a build-time-only dependency: the header is never modified, and upgrading
means replacing the file and updating the hash above.
