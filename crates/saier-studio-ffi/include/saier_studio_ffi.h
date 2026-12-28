#ifndef SAIER_STUDIO_FFI_H
#define SAIER_STUDIO_FFI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Threading, Ownership & Lifetime Rules:
 * - Each SaierStudioHandle* must be owned/serialized on a single thread (e.g., macOS MainActor).
 *   Concurrent calls on the same handle, or overlapping calls with saier_studio_destroy, are UB.
 * - Any CAMetalLayer pointer passed to saier_studio_attach_metal_layer must remain valid until
 *   saier_studio_detach_metal_layer or saier_studio_destroy returns.
 * - Caller-supplied pixel buffers (out_buf, out_rgba4) must be valid writable memory of at least
 *   the requested byte count.
 * - Strings returned by saier_studio_copy_state_json must be freed exactly once via
 *   saier_studio_free_string.
 */
typedef struct SaierStudioHandle SaierStudioHandle;

SaierStudioHandle *saier_studio_create(void);
void saier_studio_destroy(SaierStudioHandle *handle);

bool saier_studio_attach_metal_layer(
    SaierStudioHandle *handle,
    void *ca_metal_layer,
    uint32_t pixel_w,
    uint32_t pixel_h,
    float logical_w,
    float logical_h);
void saier_studio_detach_metal_layer(SaierStudioHandle *handle);
bool saier_studio_attach_swapchain_panel(
    SaierStudioHandle *handle,
    void *swapchain_panel,
    uint32_t pixel_w,
    uint32_t pixel_h,
    float logical_w,
    float logical_h);
void saier_studio_detach_surface(SaierStudioHandle *handle);
void saier_studio_resize_viewport(
    SaierStudioHandle *handle,
    uint32_t pixel_w,
    uint32_t pixel_h,
    float logical_w,
    float logical_h);
bool saier_studio_render_frame(SaierStudioHandle *handle);

void saier_studio_pointer_begin(
    SaierStudioHandle *handle,
    float sx,
    float sy,
    float pressure,
    double timestamp_ms);
void saier_studio_pointer_move(
    SaierStudioHandle *handle,
    float sx,
    float sy,
    float pressure,
    double timestamp_ms);
void saier_studio_pointer_end(SaierStudioHandle *handle);
void saier_studio_pointer_hover(SaierStudioHandle *handle, float sx, float sy);
bool saier_studio_hit_test_ruler_handle(
    const SaierStudioHandle *handle,
    float sx,
    float sy);
void saier_studio_pointer_leave(SaierStudioHandle *handle);
/* Call once per tablet sample before pointer_begin, pointer_move or a straight line. */
float saier_studio_map_pen_pressure(SaierStudioHandle *handle, float raw);
void saier_studio_set_pen_tilt(
    SaierStudioHandle *handle,
    float tilt_x_deg,
    float tilt_y_deg);
void saier_studio_set_modifiers(
    SaierStudioHandle *handle,
    bool shift,
    bool alt,
    bool ctrl,
    bool cmd,
    bool space);

typedef struct SaierViewportState {
    uint64_t viewport_revision;
    float zoom;
    float rotation_deg;
    float pan_x;
    float pan_y;
    bool flip_h;
    bool has_viewport_overlays;
} SaierViewportState;

/*
 * Interactive viewport navigation (pan_by, zoom_at, rotate_by) advances
 * SaierViewportState.viewport_revision without bumping state_revision, so
 * continuous trackpad gestures do not trigger full JSON snapshot rebuilds.
 */
void saier_studio_pan_by(SaierStudioHandle *handle, float dx, float dy);
void saier_studio_zoom_at(
    SaierStudioHandle *handle,
    float sx,
    float sy,
    float factor);
void saier_studio_rotate_by(SaierStudioHandle *handle, float delta_rad);
void saier_studio_set_rotation(SaierStudioHandle *handle, float rad);
void saier_studio_center_canvas(SaierStudioHandle *handle);

bool saier_studio_sample_color_at(
    SaierStudioHandle *handle,
    float sx,
    float sy,
    float *out_rgba4);

uint64_t saier_studio_get_state_revision(const SaierStudioHandle *handle);
uint64_t saier_studio_get_presented_frames(const SaierStudioHandle *handle);
uint64_t saier_studio_get_selection_overlay_revision(const SaierStudioHandle *handle);
char *saier_studio_copy_selection_overlay_json(const SaierStudioHandle *handle);
bool saier_studio_get_viewport_state(
    const SaierStudioHandle *handle,
    SaierViewportState *out_state);
float saier_studio_get_brush_cursor_radius_px(const SaierStudioHandle *handle);
char *saier_studio_copy_state_json(const SaierStudioHandle *handle);
char *saier_studio_print_templates_json(void);
char *saier_studio_brush_marketplace_curated_json(void);
char *saier_studio_brush_marketplace_fetch_json(
    const char *bearer_token,
    const char *expected_uid);
bool saier_studio_render_brush_package_preview_rgba(
    const char *package_json,
    uint32_t width,
    uint32_t height,
    bool dark_mode,
    uint8_t *out_buf,
    size_t buf_len);
bool saier_studio_render_print_mockup_3d_rgba(
    SaierStudioHandle *handle,
    const char *preset,
    const char *finish,
    float yaw,
    float pitch,
    float spine_mm,
    bool soft_proof,
    bool dark_mode,
    float time_sec,
    uint32_t width,
    uint32_t height,
    uint8_t *out_buf,
    size_t buf_len);
bool saier_studio_render_print_mockup_3d_rgba_v2(
    SaierStudioHandle *handle,
    const char *preset,
    const char *finish,
    float yaw,
    float pitch,
    float spine_mm,
    bool soft_proof,
    bool dark_mode,
    float time_sec,
    bool acrylic_die_cut,
    uint32_t acrylic_print_mode,
    bool acrylic_glare,
    float acrylic_margin_mm,
    uint32_t width,
    uint32_t height,
    uint8_t *out_buf,
    size_t buf_len);
bool saier_studio_dispatch_command_json(
    SaierStudioHandle *handle,
    const char *json);

bool saier_studio_copy_layer_thumbnail_rgba(
    const SaierStudioHandle *handle,
    uint64_t layer_id,
    uint8_t *out_buf,
    size_t buf_len,
    uint32_t *out_w,
    uint32_t *out_h);
bool saier_studio_copy_navigator_rgba(
    const SaierStudioHandle *handle,
    uint8_t *out_buf,
    size_t buf_len,
    uint32_t *out_w,
    uint32_t *out_h);

bool saier_studio_poll_background(SaierStudioHandle *handle);
bool saier_studio_get_reference_image_size(
    const SaierStudioHandle *handle,
    uint32_t *out_w,
    uint32_t *out_h);
bool saier_studio_copy_reference_image_rgba(
    const SaierStudioHandle *handle,
    uint8_t *out_buf,
    size_t buf_len,
    uint32_t *out_w,
    uint32_t *out_h);

void saier_studio_draw_straight_line_to(
    SaierStudioHandle *handle,
    float sx,
    float sy,
    float pressure,
    double timestamp_ms);
void saier_studio_install_panic_hook(void);
void saier_studio_record_log(
    const char *level,
    const char *source,
    const char *message);
void saier_studio_record_shell_crash(
    const char *source,
    const char *message,
    const char *detail);
/** Collects a redacted Support schema v2 diagnostics JSON string. Free with `saier_studio_free_string`. */
char *saier_studio_collect_diagnostics_v2_json(
    const SaierStudioHandle *handle,
    const char *platform,
    const char *build);
bool saier_studio_export_diagnostics_file(
    const SaierStudioHandle *handle,
    const char *path);
bool saier_studio_request_autosave_if_dirty(SaierStudioHandle *handle);
void saier_studio_autosave_if_dirty(SaierStudioHandle *handle);
void saier_studio_set_eyedropper_loupe(
    SaierStudioHandle *handle,
    bool active,
    float sx,
    float sy,
    float r,
    float g,
    float b,
    float a);
bool saier_studio_get_split_preview_size(
    const SaierStudioHandle *handle,
    uint32_t *out_w,
    uint32_t *out_h);
bool saier_studio_copy_split_preview_rgba(
    const SaierStudioHandle *handle,
    uint8_t *out_buf,
    size_t buf_len,
    uint32_t *out_w,
    uint32_t *out_h);

char *saier_studio_prepare_coordinated_save_json(
    SaierStudioHandle *handle,
    const char *req_json);
char *saier_studio_publish_staged_project_json(const char *req_json);
bool saier_studio_finalize_coordinated_save_json(
    SaierStudioHandle *handle,
    const char *req_json);

/** Exports a read-only compact `.saier` cloud snapshot. Caller owns `staging_dir` in the returned JSON and must delete it after upload or on failure. */
char *saier_studio_export_cloud_snapshot_json(
    SaierStudioHandle *handle,
    const char *req_json);

void saier_studio_free_string(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* SAIER_STUDIO_FFI_H */
