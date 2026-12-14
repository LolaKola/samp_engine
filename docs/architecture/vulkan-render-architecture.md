# Vulkan Render Architecture

## Goals

Vulkan is a single-owner subsystem. A single native viewport renderer owns its Vulkan instance, device, swapchain, pipelines, descriptor pools, command pools, buffers, images, textures and scene objects.

Tauri commands and Svelte UI must never receive Vulkan handles or mutate GPU resources directly. They submit CPU-owned commands to the render thread.

## Ownership model

| Resource / responsibility | Owner |
| --- | --- |
| `VkHandle` and thread join | Application `AppState.renderer` |
| Renderer lifecycle state | `RendererLifecycle` |
| Incoming scene / texture / preview requests | `RendererCommandSender` |
| Vulkan instance, device, queue and surface | `vk-render` thread |
| Swapchain, depth buffers and framebuffers | `vk-render` thread |
| GPU buffers, textures and descriptor sets | `vk-render` thread |
| Scene object creation, replacement and destruction | `vk-render` thread |
| Native child-window position and visibility | Tauri window command boundary |

Only one renderer instance is active in the current viewport slot. Editor and AssetPreview switch the active scene by stopping and joining the previous renderer before creating the next one.

## Bounded command queue

`renderer/queue.rs` defines a bounded `sync_channel` queue with capacity 256 and typed commands:

- `ReplaceScene`
- `SpawnModel`
- `LoadTexture`
- `AssetPreview::Load / Clear`
- `ResetCamera`

Tauri IPC commands validate CPU input, canonicalize GTA root paths and enqueue owned Rust values. The queue is non-blocking for producers:
- accepted commands get a monotonic command ID;
- a full queue returns a recoverable error instead of blocking the UI;
- a disconnected or closing renderer rejects new commands;
- no ash handle crosses the thread boundary.

The render loop drains at most eight commands per frame. This bounds command-processing time during asset bursts and preserves FIFO ordering. Consecutive AssetPreview Load/Clear requests are coalesced to the latest request within a continuous queue segment; intervening command types are never reordered. A command failure increments metrics and is logged without terminating the render loop.

Queue diagnostics include accepting state, pending count, submitted, processed, failed, rejected, discarded and superseded counters. Superseded counts Preview commands intentionally replaced before GPU execution.

## Renderer lifecycle

`renderer/lifecycle.rs` owns the explicit state machine:

`starting → running → stopping → stopped`

Any initialization, runtime or render-thread panic failure transitions to `failed` and stores its error message.

Shutdown sequence:
1. Close the command producer boundary.
2. Transition lifecycle to `stopping`.
3. Set the atomic stop flag and wake the native window loop.
4. Stop accepting or executing queued work.
5. Wait for the active GPU work to finish.
6. Discard and account for commands that were not executed.
7. Drop resources on the render thread in reverse ownership order.
8. Join the render thread before releasing the application handle.

The Tauri command `get_vulkan_renderer_status` exposes lifecycle state and queue metrics for diagnostics.

## GPU resource mutation rules

### Editor Scene replacement

New scene objects are fully prepared first. If any object fails to load, the existing scene remains intact and partially built objects are dropped by RAII. After successful preparation, the renderer swaps the scene collection and places previous objects into DeferredDropQueue with the latest successful graphics-queue submission serial. Their descriptor sets, buffers and owned textures remain alive until a frame fence advances the completed serial watermark. Actual Rust Drop and Vulkan destruction still happen on the render thread.

### AssetPreview replacement

The next DFF/optional TXD object is loaded before the old preview is removed. If loading fails, the previous preview remains visible. Clearing or replacing a preview moves the previous object into the same fence-guarded retirement queue; no global device idle is required for scene-object destruction. The queue retains descriptor sets, buffers and textures as one RAII-owned object graph until every earlier graphics-queue submission has completed.

### Fallback texture replacement

A replacement texture is created before the old texture is changed. The renderer waits for GPU idle, updates the shared fallback descriptor set to the new ImageView/Sampler, then drops the old texture.

### Frame and swapchain resources

The frame loop keeps per-frame fences and acquire semaphores. Every successful graphics queue_submit receives a monotonic submission serial. FrameFenceTracker associates serials with reusable frame slots and advances a completion watermark only after the matching fence has signalled. The renderer uses the single graphics queue, so completion of serial N also completes all earlier submissions on that queue.

DeferredDropQueue retains replaced Editor and AssetPreview object collections until their retire serial is covered by the completion watermark. A device-idle boundary (texture descriptor replacement, swapchain recreation or shutdown) advances the watermark to the latest submitted serial and drains eligible items. The queue itself is local to the render thread; only atomic counters are shared with lifecycle diagnostics.

Fallback texture replacement still waits for device idle before changing the shared descriptor set. Keeping the old image alive alone would not make an in-use descriptor set safe to update. Swapchain recreation also retains its explicit idle boundary until frame-boundary swapchain retirement is implemented.

## Application boundary

The AppState renderer mutex protects only the active `VkHandle` slot. It does not expose a `Gpu`, `ash::Device`, queue, image, buffer or descriptor set. Public renderer functions are command submission or native window operations.

Frontend IPC is routed through `src/lib/features/vulkan/application/renderer-client.ts`. Components do not call Vulkan Tauri commands directly. Renderer lifecycle and queue snapshots are described by the matching TypeScript contracts in `src/lib/features/vulkan/domain/contracts.ts`.

`resize` / `set_visible` operate on the native child HWND and atomics; all Vulkan swapchain and GPU work responding to resize stays in the renderer loop.

## Invariants

1. Vulkan handles are created, used and destroyed only on the owning render thread.
2. Tauri and UI code submit typed CPU-owned messages only.
3. The command queue is bounded and non-blocking for producers.
4. A command failure does not silently kill the render loop.
5. GPU resources are not destroyed while an in-flight frame can reference them.
6. Renderer shutdown closes the command boundary before joining the thread.
7. Commands left in the queue at shutdown are accounted for as discarded.
8. Scene resources retired during rendering are destroyed only after a covering frame fence or device-idle boundary.
9. Deferred-retirement counters and submission serial watermarks are inspectable through the renderer diagnostic snapshot.
10. Renderer failure and command-queue counters are inspectable through a diagnostic IPC snapshot.
11. Rust Visual Compiler remains the only production Pawn Codegen; Vulkan architecture does not introduce a frontend code generator.

## Next work

- Move swapchain recreation to a frame-boundary state transition with explicit old-swapchain retirement.
- Replace the fallback texture shared descriptor set with frame-scoped descriptor sets so texture swaps can avoid global device idle safely.
- Move swapchain recreation to an explicit frame-boundary retirement state, then retire old swapchain generations with fences.
- Introduce staging upload batches and GPU upload budgets.
- Add device-lost recovery and renderer restart policy.
- Separate Editor and AssetPreview viewport slots only when simultaneous viewports become a product requirement.
