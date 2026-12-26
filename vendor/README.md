# Patched dependencies

Cargo uses these copies instead of the crates.io releases, through `[patch.crates-io]` in the
workspace's `Cargo.toml`. Each is the published source with the change described here and without
its benches.

## gpui_renderer_wgpu 0.3.0

GPUI starts Vulkan and OpenGL together and then almost always draws with Vulkan. On Linux the
unused OpenGL driver takes about 60 ms of the launch and keeps about 100 MB of libraries in
memory. The copy looks for a real GPU through Vulkan alone first, and starts OpenGL only when
there is none. The adapter it ends up with is the one the original picks.

- `src/wgpu_renderer.rs`: `create_context`, which `WgpuRenderer::new` and `recover` call.
- `src/wgpu_context.rs`: `Accept`, `instance_on`, `new_on_real_gpu` and `tries_vulkan_first`.

When GPUI is updated, Cargo warns that the patch is unused. Copy the change to the new version if
its `WgpuContext::instance` still asks for `VULKAN | GL`, or else remove this folder and the patch.
