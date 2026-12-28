# Patched dependencies

Cargo uses these copies instead of the crates.io releases, through `[patch.crates-io]` in the
workspace's `Cargo.toml`. Each is the published source with the changes described here and without
its benches.

## gpui_renderer_wgpu 0.3.0

GPUI starts Vulkan and OpenGL together and then almost always draws with Vulkan. On Linux the
unused OpenGL driver takes about 60 ms of the launch and keeps about 100 MB of libraries in
memory. The copy looks for a real GPU through Vulkan alone first, and starts OpenGL only when
there is none. The adapter it ends up with is the one the original picks.

- `src/wgpu_renderer.rs`: `create_context`, which `WgpuRenderer::new` and `recover` call.
- `src/wgpu_context.rs`: `Accept`, `instance_on` and `new_on_real_gpu`.

The local copy also carries the following renderer fixes:

- `src/wgpu_atlas.rs`: refresh the maximum texture dimension after device loss.
  Removal by key and by predicate share one path that releases the atlas lock before polling.
- `src/shaders.wgsl`: apply opacity once to straight and wavy text decorations.
- `src/wgpu_renderer.rs`: clamp drawable dimensions on all configuration paths.
  Share the instance and sprite drawing code, including partial texel uploads on WebGL.
  The unused video pipeline and its shader entries are omitted; GPUI video is Metal-only.
- `src/cosmic_text_system.rs`: share fallback span generation with the empty-chain fast path.
  The fallback tests exercise non-ASCII characters, not just the ASCII shortcut.

When GPUI is updated, check the new version for the device limit, opacity and surface fixes
before dropping them. Port the Linux startup change only if `WgpuContext::instance` still
asks for `VULKAN | GL`. The cleanup alone is not a reason to keep a fork. Once the fixes and
startup change are upstream, remove this folder and the patch.
