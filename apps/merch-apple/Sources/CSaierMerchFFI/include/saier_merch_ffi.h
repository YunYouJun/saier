#ifndef SAIER_MERCH_FFI_H
#define SAIER_MERCH_FFI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Threading, Ownership & Lifetime Rules:
 * - Each SaierMerchHandle* must be owned/serialized on a single thread (e.g., MainActor / UI thread).
 *   Concurrent calls on the same handle, or overlapping calls with merch_engine_destroy, are UB.
 * - Any native surface pointer passed to merch_attach_metal_layer (CAMetalLayer*) or
 *   merch_attach_swapchain_panel (ISwapChainPanelNative*) must remain alive until
 *   merch_detach_surface or merch_engine_destroy returns.
 * - Strings returned by merch_copy_* / merch_dispatch_command_json / merch_export_guide_svg must
 *   be freed exactly once via merch_free_string.
 * - Byte buffers allocated by merch_export_sheet_png / merch_save_project_bytes /
 *   merch_render_motion_frame_rgba must be freed exactly once via merch_free_bytes.
 */
typedef struct SaierMerchHandle SaierMerchHandle;

typedef struct SaierMerchFrameEvents {
    double pose_amount;
    double pose_velocity;
    double star_x;
    bool star_touching;
    bool star_impact_triggered;
    double peel_delta;
    int32_t audio_cue;
} SaierMerchFrameEvents;

typedef struct SaierMerchCameraPose {
    float yaw_rad;
    float pitch_rad;
    float zoom;
    bool playing;
} SaierMerchCameraPose;

SaierMerchHandle *merch_engine_create(void);
void merch_engine_destroy(SaierMerchHandle *handle);

bool merch_attach_metal_layer(
    SaierMerchHandle *handle,
    void *ca_metal_layer,
    uint32_t pixel_w,
    uint32_t pixel_h);
bool merch_attach_swapchain_panel(
    SaierMerchHandle *handle,
    void *swapchain_panel,
    uint32_t pixel_w,
    uint32_t pixel_h);
void merch_detach_surface(SaierMerchHandle *handle);
void merch_resize_viewport(SaierMerchHandle *handle, uint32_t pixel_w, uint32_t pixel_h);
bool merch_render_frame(SaierMerchHandle *handle);
uint64_t merch_get_presented_frames(const SaierMerchHandle *handle);

uint64_t merch_get_state_revision(const SaierMerchHandle *handle);
char *merch_copy_state_json(const SaierMerchHandle *handle);
char *merch_copy_templates_json(void);
char *merch_dispatch_command_json(SaierMerchHandle *handle, const char *command_json);

bool merch_set_artwork_rgba(
    SaierMerchHandle *handle,
    const uint8_t *rgba,
    uint32_t width,
    uint32_t height,
    const char *name);
bool merch_set_foil_mask_rgba(
    SaierMerchHandle *handle,
    const uint8_t *rgba,
    uint32_t width,
    uint32_t height);
void merch_clear_foil_mask(SaierMerchHandle *handle);
bool merch_set_text_overlay_rgba(
    SaierMerchHandle *handle,
    const uint8_t *rgba,
    uint32_t width,
    uint32_t height);
void merch_clear_text_overlay(SaierMerchHandle *handle);

/* Hot-path numeric gesture APIs (zero JSON serialization). */
void merch_pan_artwork(SaierMerchHandle *handle, double dx_frac, double dy_frac);
void merch_zoom_artwork(SaierMerchHandle *handle, double factor);
void merch_rotate_artwork(SaierMerchHandle *handle, double delta_deg);
void merch_commit_gesture(SaierMerchHandle *handle);

void merch_set_camera(SaierMerchHandle *handle, float yaw_rad, float pitch_rad, float zoom);
void merch_set_styling_yaw(SaierMerchHandle *handle, double yaw_deg);
void merch_set_compare_tilt(SaierMerchHandle *handle, float degrees);
SaierMerchFrameEvents merch_motion_scrub(SaierMerchHandle *handle, double amount, double angle, double side);
SaierMerchFrameEvents merch_motion_tick(SaierMerchHandle *handle, double dt_secs);
void merch_motion_set_dragging(SaierMerchHandle *handle, bool dragging);
bool merch_motion_is_active(const SaierMerchHandle *handle);
SaierMerchCameraPose merch_turntable_tick(SaierMerchHandle *handle, double dt_secs);

/* Exports (caller frees *out_ptr with merch_free_bytes / return value with merch_free_string). */
bool merch_export_sheet_png(
    SaierMerchHandle *handle,
    const char *kind,
    uint8_t **out_ptr,
    size_t *out_len);
char *merch_export_guide_svg(SaierMerchHandle *handle);
bool merch_export_print_bundle_zip(
    SaierMerchHandle *handle,
    uint8_t **out_ptr,
    size_t *out_len);
bool merch_export_print_pdf(
    SaierMerchHandle *handle,
    bool cmyk,
    uint8_t **out_ptr,
    size_t *out_len);
bool merch_export_print_psd(
    SaierMerchHandle *handle,
    bool cmyk,
    uint8_t **out_ptr,
    size_t *out_len);
char *merch_copy_delivery_filename(const SaierMerchHandle *handle, const char *kind);
bool merch_render_motion_frame_rgba(
    SaierMerchHandle *handle,
    double time_secs,
    uint32_t width,
    uint32_t height,
    uint8_t **out_ptr,
    size_t *out_len,
    SaierMerchFrameEvents *out_events);
bool merch_render_turntable_frame_rgba(
    SaierMerchHandle *handle,
    double phase,
    uint32_t width,
    uint32_t height,
    uint8_t **out_ptr,
    size_t *out_len);

bool merch_export_stage_png(
    SaierMerchHandle *handle,
    const char *view_mode,
    uint32_t width,
    uint32_t height,
    uint8_t **out_ptr,
    size_t *out_len);
bool merch_synthesize_cue_pcm(
    int32_t cue_id,
    double amount,
    float **out_ptr,
    size_t *out_len);
bool merch_synthesize_soundtrack_pcm(
    SaierMerchHandle *handle,
    float **out_ptr,
    size_t *out_len);

bool merch_save_project_bytes(
    SaierMerchHandle *handle,
    uint8_t **out_ptr,
    size_t *out_len);
bool merch_load_project_bytes(
    SaierMerchHandle *handle,
    const uint8_t *data,
    size_t len);

void merch_free_string(char *ptr);
void merch_free_bytes(uint8_t *ptr, size_t len);
void merch_free_f32(float *ptr, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* SAIER_MERCH_FFI_H */
