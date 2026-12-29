using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml.Controls;
using SaierMerchWin.Interop;
using SaierMerchWin.Models;
using Windows.Graphics.Imaging;
using Windows.Storage;

namespace SaierMerchWin.Services;

/// <summary>
/// Stateful zero-reflection bridge owning a single <c>SaierMerchHandle*</c> for WinUI 3.
/// Achieves 100% parity with <c>MerchEngineBridge.swift</c> on Apple platforms.
/// </summary>
internal sealed partial class MerchSession : IDisposable
{
    private readonly struct DecodedSample
    {
        public string Name { get; init; }
        public uint Width { get; init; }
        public uint Height { get; init; }
        public byte[] Rgba { get; init; }
    }

    private enum SampleKind
    {
        Avatar,
        Chibi,
        Portrait,
    }

    private nint _handle;
    private readonly object _handleLock = new();
    private SwapChainPanelDpiProxy? _dpiProxy;
    private bool _attached;
    private readonly Dictionary<SampleKind, DecodedSample> _demoSamples = [];

    public IReadOnlyList<MerchTemplatePreset> Templates { get; }
    public MerchStateSnapshot State { get; private set; }
    public bool IsDemoMode { get; private set; }
    public bool IsAttached => _attached && _handle != 0;
    public bool FeedbackEnabled { get; set; }
    public string LastError { get; private set; } = "";

    public event Action? StateChanged;
    public event Action? NeedsRedraw;

    public MerchSession()
    {
        _handle = MerchFfi.merch_engine_create();
        Templates = LoadTemplates();
        State = ReadState() ?? new MerchStateSnapshot();
        UploadBuiltInDemoArtwork();
    }

    private static List<MerchTemplatePreset> LoadTemplates()
    {
        string json = MerchFfi.TakeOwnedString(MerchFfi.merch_copy_templates_json());
        if (string.IsNullOrWhiteSpace(json))
        {
            return [];
        }
        return JsonSerializer.Deserialize(json, MerchJsonContext.Default.ListMerchTemplatePreset) ?? [];
    }

    private MerchStateSnapshot? ReadState()
    {
        if (_handle == 0)
        {
            return null;
        }
        string json = MerchFfi.TakeOwnedString(MerchFfi.merch_copy_state_json(_handle));
        if (string.IsNullOrWhiteSpace(json))
        {
            return null;
        }
        return JsonSerializer.Deserialize(json, MerchJsonContext.Default.MerchStateSnapshot);
    }

    public string RawStateJson()
    {
        if (_handle == 0)
        {
            return "{}";
        }
        string json = MerchFfi.TakeOwnedString(MerchFfi.merch_copy_state_json(_handle));
        return string.IsNullOrWhiteSpace(json) ? "{}" : json;
    }

    /// <summary>
    /// Asynchronously loads the bundled canonical XiaoYun illustrations from <c>Assets/DemoArt/</c>
    /// (matching <c>MerchEngineBridge.swift</c> and <c>apps/merch/src/workshop.ts</c>).
    /// Falls back silently to the procedural gradient if files are unavailable.
    /// </summary>
    public async Task LoadDemoSamplesAsync()
    {
        string demoDir = Path.Combine(AppContext.BaseDirectory, "Assets", "DemoArt");
        if (!Directory.Exists(demoDir))
        {
            return;
        }

        (SampleKind Kind, string FileName, string DisplayName)[] specs =
        [
            (SampleKind.Avatar, "yun-good-with-bg.jpg", "云游君头像.jpg"),
            (SampleKind.Chibi, "yun-good-alpha-compressed.png", "小云点赞.png"),
            (SampleKind.Portrait, "yun-alpha-compressed.webp", "小云立绘.webp"),
        ];

        foreach (var (kind, fileName, displayName) in specs)
        {
            string fullPath = Path.Combine(demoDir, fileName);
            if (!File.Exists(fullPath))
            {
                continue;
            }
            try
            {
                var file = await StorageFile.GetFileFromPathAsync(fullPath);
                using var stream = await file.OpenAsync(FileAccessMode.Read);
                var decoder = await BitmapDecoder.CreateAsync(stream);
                var pixelData = await decoder.GetPixelDataAsync(
                    BitmapPixelFormat.Rgba8,
                    BitmapAlphaMode.Straight,
                    new BitmapTransform(),
                    ExifOrientationMode.RespectExifOrientation,
                    ColorManagementMode.DoNotColorManage);
                _demoSamples[kind] = new DecodedSample
                {
                    Name = displayName,
                    Width = decoder.PixelWidth,
                    Height = decoder.PixelHeight,
                    Rgba = pixelData.DetachPixelData(),
                };
            }
            catch
            {
                // Ignore individual decode failures (e.g. missing WebP codec on stripped Windows SKUs).
            }
        }

        if (_demoSamples.Count > 0)
        {
            IsDemoMode = true;
            ApplyDemoArtwork(State.Spec);
            var poster = State.Poster;
            poster.Title = "小云的晴天";
            poster.Author = "";
            SetPoster(poster);
        }
    }

    private static SampleKind SampleKindFor(MerchTemplateSpec spec)
    {
        if (spec.StandeeSlotMm is not null || spec.SpineWidthMm is not null || spec.Id == "paper_laser_ticket")
        {
            return SampleKind.Portrait;
        }
        return (spec.Category == "acrylic" || spec.IsDieCutSticker) ? SampleKind.Chibi : SampleKind.Avatar;
    }

    private static MerchArtworkTransform DemoInitialTransform(MerchTemplateSpec spec, SampleKind kind)
    {
        if (kind == SampleKind.Avatar && spec.Category == "badge" && spec.Shape != "circle")
        {
            return new MerchArtworkTransform
            {
                OffsetX = 0,
                OffsetY = spec.Shape == "heart" ? -0.11 : -0.16,
                Scale = 1,
                Rotation = 0,
            };
        }
        if (kind == SampleKind.Portrait && spec.Id == "paper_laser_ticket")
        {
            return new MerchArtworkTransform { OffsetX = -0.01, OffsetY = 0, Scale = 0.78, Rotation = 0 };
        }
        if (kind == SampleKind.Portrait && spec.SpineWidthMm is not null)
        {
            return new MerchArtworkTransform { OffsetX = 0.25, OffsetY = 0, Scale = 0.9, Rotation = 0 };
        }
        if (kind == SampleKind.Portrait && spec.StandeeSlotMm is not null)
        {
            return new MerchArtworkTransform { OffsetX = 0, OffsetY = -0.015, Scale = 0.9, Rotation = 0 };
        }
        if (spec.Category == "acrylic" || spec.IsDieCutSticker)
        {
            return new MerchArtworkTransform
            {
                OffsetX = 0,
                OffsetY = spec.StandeeSlotMm is not null ? 0.12 : 0,
                Scale = 0.82,
                Rotation = 0,
            };
        }
        return new MerchArtworkTransform { OffsetX = 0, OffsetY = 0, Scale = 1, Rotation = 0 };
    }

    private void ApplyDemoArtwork(MerchTemplateSpec spec)
    {
        var preferred = SampleKindFor(spec);
        DecodedSample? sample = _demoSamples.TryGetValue(preferred, out var s1) ? s1
            : _demoSamples.TryGetValue(SampleKind.Avatar, out var s2) ? s2
            : _demoSamples.TryGetValue(SampleKind.Chibi, out var s3) ? s3
            : _demoSamples.TryGetValue(SampleKind.Portrait, out var s4) ? s4
            : null;
        if (sample is null)
        {
            return;
        }
        _ = SetArtworkRgbaInternal(sample.Value.Rgba, sample.Value.Width, sample.Value.Height, sample.Value.Name, markUserImport: false);
        var t = DemoInitialTransform(spec, preferred);
        SetTransform(t, live: false);
    }

    public bool AttachSwapChainPanel(SwapChainPanel panel, uint pixelW, uint pixelH, float scaleX, float scaleY)
    {
        lock (_handleLock)
        {
            if (_handle == 0)
            {
                return false;
            }
            DetachSurface();
            _attached = MerchFfi.AttachSwapChainPanel(_handle, panel, pixelW, pixelH, scaleX, scaleY, out _dpiProxy);
            if (_attached)
            {
                _ = RenderFrame();
            }
            return _attached;
        }
    }

    public void ResizeViewport(uint pixelW, uint pixelH, float scaleX, float scaleY)
    {
        lock (_handleLock)
        {
            if (_handle == 0 || !_attached)
            {
                return;
            }
            _dpiProxy?.UpdateScale(scaleX, scaleY);
            MerchFfi.merch_resize_viewport(_handle, pixelW, pixelH);
            _ = RenderFrame();
        }
    }

    public void DetachSurface()
    {
        lock (_handleLock)
        {
            if (_handle != 0 && _attached)
            {
                _attached = false;
                _dpiProxy?.ReleaseSwapChain();
                _dpiProxy = null;
                MerchFfi.merch_detach_surface(_handle);
            }
        }
    }

    public bool RenderFrame()
    {
        lock (_handleLock)
        {
            if (_handle == 0 || !_attached)
            {
                return false;
            }
            return MerchFfi.merch_render_frame(_handle);
        }
    }

    public ulong PresentedFrames
    {
        get
        {
            lock (_handleLock)
            {
                return _handle == 0 ? 0 : MerchFfi.merch_get_presented_frames(_handle);
            }
        }
    }

    public void SetMotionDragging(bool dragging)
    {
        lock (_handleLock)
        {
            if (_handle == 0) return;
            MerchFfi.merch_motion_set_dragging(_handle, dragging);
        }
    }

    public bool IsMotionActive
    {
        get
        {
            lock (_handleLock)
            {
                return _handle != 0 && MerchFfi.merch_motion_is_active(_handle);
            }
        }
    }

    public void TickMotion(double dtSecs)
    {
        SaierMerchFrameEvents ev;
        lock (_handleLock)
        {
            if (_handle == 0) return;
            ev = MerchFfi.merch_motion_tick(_handle, dtSecs);
        }
        State.MotionPose.Amount = ev.PoseAmount;
        State.MotionPose.Velocity = ev.PoseVelocity;
        NeedsRedraw?.Invoke();
    }

    public void TickTurntable(double dtSecs)
    {
        SaierMerchCameraPose pose;
        lock (_handleLock)
        {
            if (_handle == 0) return;
            pose = MerchFfi.merch_turntable_tick(_handle, dtSecs);
        }
        State.CameraYaw = pose.YawRad;
        State.CameraPitch = pose.PitchRad;
        State.Zoom = pose.Zoom;
        State.TurntablePlaying = pose.Playing;
        NeedsRedraw?.Invoke();
    }

    public bool DispatchRawCommandJson(string cmdJson)
    {
        if (_handle == 0 || string.IsNullOrWhiteSpace(cmdJson))
        {
            return false;
        }
        string resJson = MerchFfi.TakeOwnedString(MerchFfi.merch_dispatch_command_json(_handle, cmdJson));
        if (string.IsNullOrWhiteSpace(resJson))
        {
            LastError = "引擎指令无响应。";
            return false;
        }
        try
        {
            var next = JsonSerializer.Deserialize(resJson, MerchJsonContext.Default.MerchStateSnapshot);
            if (next is not null)
            {
                State = next;
                LastError = "";
                StateChanged?.Invoke();
                NeedsRedraw?.Invoke();
                return true;
            }
        }
        catch (JsonException ex)
        {
            LastError = ex.Message;
        }
        return false;
    }

    private bool DispatchJson(Action<Utf8JsonWriter> writePayload)
    {
        if (_handle == 0)
        {
            return false;
        }
        using var ms = new MemoryStream();
        using (var writer = new Utf8JsonWriter(ms))
        {
            writer.WriteStartObject();
            writePayload(writer);
            writer.WriteEndObject();
        }
        return DispatchRawCommandJson(Encoding.UTF8.GetString(ms.ToArray()));
    }

    public void SelectTemplate(string id)
    {
        ulong revBefore = State.StateRevision;
        if (!DispatchJson(w =>
        {
            w.WriteString("cmd", "select_template");
            w.WriteString("id", id);
        }))
        {
            return;
        }
        if (IsDemoMode && _demoSamples.Count > 0 && State.StateRevision != revBefore)
        {
            ApplyDemoArtwork(State.Spec);
        }
    }

    public void UpdateDpi(double dpi) => UpdateSpecNumber("dpi", Math.Clamp(Math.Round(dpi), 72, 2400));

    public void UpdateSpecNumber(string key, double value) => DispatchJson(w =>
    {
        w.WriteString("cmd", "update_spec");
        w.WriteStartObject("patch");
        w.WriteNumber(key, value);
        w.WriteEndObject();
    });

    public void UpdateSpecBool(string key, bool value) => DispatchJson(w =>
    {
        w.WriteString("cmd", "update_spec");
        w.WriteStartObject("patch");
        w.WriteBoolean(key, value);
        w.WriteEndObject();
    });

    public void UpdatePunchHole(double offsetTopMm, double diameterMm) => DispatchJson(w =>
    {
        w.WriteString("cmd", "update_spec");
        w.WriteStartObject("patch");
        w.WriteStartObject("punch_hole_mm");
        w.WriteNumber("offset_top_mm", Math.Max(0, offsetTopMm));
        w.WriteNumber("diameter_mm", Math.Max(0.5, diameterMm));
        w.WriteEndObject();
        w.WriteEndObject();
    });

    public void UpdateCutPolicy(string defaultMode, bool allowAlpha, double? marginMm) => DispatchJson(w =>
    {
        w.WriteString("cmd", "update_spec");
        w.WriteStartObject("patch");
        w.WriteStartObject("cut_policy");
        w.WriteString("default_mode", defaultMode);
        w.WriteBoolean("allow_alpha", allowAlpha);
        if (marginMm is double mm)
        {
            w.WriteNumber("margin_mm", Math.Clamp(mm, 0.5, 20.0));
        }
        w.WriteEndObject();
        w.WriteEndObject();
    });

    public void UpdateStandeeSlot(double widthMm, double heightMm) => DispatchJson(w =>
    {
        w.WriteString("cmd", "update_spec");
        w.WriteStartObject("patch");
        w.WriteStartObject("standee_slot_mm");
        w.WriteNumber("width_mm", Math.Max(1, widthMm));
        w.WriteNumber("height_mm", Math.Max(0.5, heightMm));
        w.WriteEndObject();
        w.WriteEndObject();
    });

    public void ResetSpec() => DispatchJson(w => w.WriteString("cmd", "reset_spec"));

    public void SetTransform(MerchArtworkTransform transform, bool live = false) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_transform");
        w.WriteStartObject("transform");
        w.WriteNumber("offsetX", transform.OffsetX);
        w.WriteNumber("offsetY", transform.OffsetY);
        w.WriteNumber("scale", Math.Clamp(transform.Scale, 0.05, 10.0));
        w.WriteNumber("rotation", transform.Rotation);
        w.WriteEndObject();
        w.WriteBoolean("live", live);
    });

    public void FitArtwork(string mode)
    {
        if (mode == "reset" && IsDemoMode && _demoSamples.Count > 0)
        {
            ApplyDemoArtwork(State.Spec);
            return;
        }
        DispatchJson(w =>
        {
            w.WriteString("cmd", "fit_artwork");
            w.WriteString("mode", mode);
        });
    }

    public void ToggleGuide(string role) => DispatchJson(w =>
    {
        w.WriteString("cmd", "toggle_guide");
        w.WriteString("role", role);
    });

    public void SetDieCut(bool enabled) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_die_cut");
        w.WriteBoolean("enabled", enabled);
    });

    public void SetSoftProof(bool enabled) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_soft_proof");
        w.WriteBoolean("enabled", enabled);
    });

    public void Undo() => DispatchJson(w => w.WriteString("cmd", "undo"));
    public void Redo() => DispatchJson(w => w.WriteString("cmd", "redo"));

    public void SetViewMode(string mode) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_view_mode");
        w.WriteString("mode", mode);
    });

    public void SetTheme(string theme) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_theme");
        w.WriteString("theme", theme);
    });

    public void SetThickness(double mm) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_thickness");
        w.WriteNumber("mm", Math.Clamp(mm, 0.01, 100.0));
    });

    public void ResetThickness() => DispatchJson(w => w.WriteString("cmd", "reset_thickness"));

    public void SetStyling(MerchStyling styling) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_styling");
        w.WriteStartObject("styling");
        w.WriteString("finish", styling.Finish);
        w.WriteString("foil", styling.Foil);
        w.WriteBoolean("shadow", styling.Shadow);
        w.WriteBoolean("ring", styling.Ring);
        w.WriteNumber("yaw", styling.Yaw);
        w.WriteNumber("gloss", styling.Gloss);
        w.WriteEndObject();
    });

    public void ResetStyling() => DispatchJson(w => w.WriteString("cmd", "reset_styling"));

    public void SetPoster(MerchPosterSettings poster) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_poster");
        w.WriteStartObject("poster");
        w.WriteString("scene", poster.Scene);
        w.WriteString("palette", poster.Palette);
        w.WriteString("shape", poster.Shape);
        w.WriteString("title", poster.Title);
        w.WriteString("author", poster.Author);
        w.WriteEndObject();
    });

    public void SetMotion(MerchMotionPrefs motion) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_motion");
        w.WriteStartObject("motion");
        w.WriteString("action", motion.Action);
        w.WriteBoolean("cutout", motion.Cutout);
        w.WriteString("videoShape", motion.VideoShape);
        w.WriteEndObject();
    });

    public void SetMotionPlaying(bool playing) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_motion_playing");
        w.WriteBoolean("playing", playing);
    });

    public void ResetMotion() => DispatchJson(w => w.WriteString("cmd", "reset_motion"));

    public void SetTurntable(MerchTurntablePrefs prefs, bool autoplay = false) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_turntable");
        w.WriteStartObject("turntable");
        w.WriteString("preset", prefs.Preset);
        w.WriteString("speed", prefs.Speed);
        w.WriteString("videoShape", prefs.VideoShape);
        w.WriteEndObject();
        w.WriteBoolean("autoplay", autoplay);
    });

    public void SetTurntablePlaying(bool playing) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_turntable_playing");
        w.WriteBoolean("playing", playing);
    });

    public void SetCompare(string reference, string angle) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_compare");
        w.WriteString("reference", reference);
        w.WriteString("angle", angle);
    });

    public void SetCompareTilt(double degrees) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_compare_tilt");
        w.WriteNumber("degrees", Math.Clamp(degrees, 0.0, 90.0));
    });

    public void PanArtwork(double dxFrac, double dyFrac)
    {
        if (_handle == 0) return;
        MerchFfi.merch_pan_artwork(_handle, dxFrac, dyFrac);
        NeedsRedraw?.Invoke();
    }

    public void ZoomArtwork(double factor)
    {
        if (_handle == 0) return;
        MerchFfi.merch_zoom_artwork(_handle, factor);
        NeedsRedraw?.Invoke();
    }

    public void RotateArtwork(double deltaDeg)
    {
        if (_handle == 0) return;
        MerchFfi.merch_rotate_artwork(_handle, deltaDeg);
        NeedsRedraw?.Invoke();
    }

    public void CommitGesture()
    {
        if (_handle == 0) return;
        MerchFfi.merch_commit_gesture(_handle);
        if (ReadState() is { } next)
        {
            State = next;
            StateChanged?.Invoke();
        }
        NeedsRedraw?.Invoke();
    }

    public void SetCamera(float yawRad, float pitchRad, float zoom)
    {
        if (_handle == 0) return;
        float tau = MathF.PI * 2f;
        float wrappedYaw = (((yawRad + MathF.PI) % tau) + tau) % tau - MathF.PI;
        float clampedPitch = Math.Clamp(pitchRad, -1.4f, 1.4f);
        float clampedZoom = Math.Clamp(zoom, 0.25f, 4.0f);
        State.CameraYaw = wrappedYaw;
        State.CameraPitch = clampedPitch;
        State.Zoom = clampedZoom;
        MerchFfi.merch_set_camera(_handle, wrappedYaw, clampedPitch, clampedZoom);
        NeedsRedraw?.Invoke();
    }

    public void SetStylingYawLive(double yawDeg)
    {
        if (_handle == 0) return;
        double clamped = Math.Clamp(yawDeg, -45.0, 45.0);
        State.Styling.Yaw = clamped;
        MerchFfi.merch_set_styling_yaw(_handle, clamped);
        NeedsRedraw?.Invoke();
    }

    public void SetCompareTiltLive(double degrees)
    {
        if (_handle == 0) return;
        float clamped = (float)Math.Clamp(degrees, 0.0, 90.0);
        State.CompareTiltDeg = clamped;
        State.CompareAngle = clamped < 15f ? "front" : (clamped > 78f ? "side" : "tilted");
        MerchFfi.merch_set_compare_tilt(_handle, clamped);
        NeedsRedraw?.Invoke();
    }

    public void CommitLiveUiSync() => StateChanged?.Invoke();

    public void ScrubMotion(double amount, double angle = 0.72, double side = 1.0)
    {
        if (_handle == 0) return;
        double clamped = (State.Motion.Action is "swing" or "shaker")
            ? Math.Clamp(amount, -1.0, 1.0)
            : Math.Clamp(amount, 0.0, 1.0);
        double safeAngle = double.IsFinite(angle) ? angle : State.MotionPose.Angle;
        double safeSide = (double.IsFinite(side) && side != 0.0) ? Math.CopySign(1.0, side) : State.MotionPose.Side;
        State.MotionPose.Amount = clamped;
        State.MotionPose.Angle = safeAngle;
        State.MotionPose.Side = safeSide;
        _ = MerchFfi.merch_motion_scrub(_handle, clamped, safeAngle, safeSide);
        NeedsRedraw?.Invoke();
    }

    private unsafe bool SetArtworkRgbaInternal(byte[] rgba, uint width, uint height, string name, bool markUserImport)
    {
        if (_handle == 0 || rgba.Length != checked((int)(width * height * 4)))
        {
            return false;
        }
        bool ok;
        fixed (byte* ptr = rgba)
        {
            ok = MerchFfi.merch_set_artwork_rgba(_handle, ptr, width, height, name);
        }
        if (ok && ReadState() is { } next)
        {
            State = next;
            LastError = "";
            if (markUserImport)
            {
                IsDemoMode = false;
                var p = next.Poster;
                p.Title = "";
                p.Author = "";
                SetPoster(p);
            }
            StateChanged?.Invoke();
            NeedsRedraw?.Invoke();
        }
        return ok;
    }

    public bool SetArtworkRgba(byte[] rgba, uint width, uint height, string name) =>
        SetArtworkRgbaInternal(rgba, width, height, name, markUserImport: true);

    public unsafe bool SetFoilMaskRgba(byte[] rgba, uint width, uint height)
    {
        if (_handle == 0 || rgba.Length != checked((int)(width * height * 4)))
        {
            return false;
        }
        bool ok;
        fixed (byte* ptr = rgba)
        {
            ok = MerchFfi.merch_set_foil_mask_rgba(_handle, ptr, width, height);
        }
        if (ok && ReadState() is { } next)
        {
            State = next;
            StateChanged?.Invoke();
            NeedsRedraw?.Invoke();
        }
        return ok;
    }

    public void ClearFoilMask()
    {
        if (_handle == 0) return;
        MerchFfi.merch_clear_foil_mask(_handle);
        if (ReadState() is { } next)
        {
            State = next;
            StateChanged?.Invoke();
            NeedsRedraw?.Invoke();
        }
    }

    public bool SetTextOverlayRgba(byte[] rgba, uint width, uint height)
    {
        lock (_handleLock)
        {
            if (_handle == 0 || rgba.Length != checked((int)(width * height * 4)))
            {
                return false;
            }
            bool ok;
            unsafe
            {
                fixed (byte* ptr = rgba)
                {
                    ok = MerchFfi.merch_set_text_overlay_rgba(_handle, ptr, width, height);
                }
            }
            if (ok)
            {
                NeedsRedraw?.Invoke();
            }
            return ok;
        }
    }

    public void ClearTextOverlay()
    {
        lock (_handleLock)
        {
            if (_handle == 0) return;
            MerchFfi.merch_clear_text_overlay(_handle);
        }
        NeedsRedraw?.Invoke();
    }

    public async Task<bool> ImportImageFileAsync(StorageFile file, bool asFoilMask = false)
    {
        try
        {
            using var stream = await file.OpenAsync(FileAccessMode.Read);
            var decoder = await BitmapDecoder.CreateAsync(stream);
            var pixelData = await decoder.GetPixelDataAsync(
                BitmapPixelFormat.Rgba8,
                BitmapAlphaMode.Straight,
                new BitmapTransform(),
                ExifOrientationMode.RespectExifOrientation,
                ColorManagementMode.DoNotColorManage);
            byte[] rgba = pixelData.DetachPixelData();
            return asFoilMask
                ? SetFoilMaskRgba(rgba, decoder.PixelWidth, decoder.PixelHeight)
                : SetArtworkRgba(rgba, decoder.PixelWidth, decoder.PixelHeight, file.Name);
        }
        catch (Exception ex)
        {
            LastError = $"无法解码图片：{ex.Message}";
            return false;
        }
    }

    public byte[]? ExportSheetPng(string kind)
    {
        if (_handle == 0) return null;
        if (!MerchFfi.merch_export_sheet_png(_handle, kind, out nint ptr, out nuint len))
        {
            LastError = "PNG 导出失败。";
            return null;
        }
        return MerchFfi.TakeOwnedBytes(ptr, len);
    }

    public byte[]? ExportStagePng(string mode, uint width, uint height)
    {
        if (_handle == 0) return null;
        if (!MerchFfi.merch_export_stage_png(_handle, mode, width, height, out nint ptr, out nuint len))
        {
            LastError = "舞台图片导出失败。";
            return null;
        }
        return MerchFfi.TakeOwnedBytes(ptr, len);
    }

    public string ExportGuideSvg()
    {
        if (_handle == 0) return "";
        return MerchFfi.TakeOwnedString(MerchFfi.merch_export_guide_svg(_handle));
    }

    public byte[]? ExportPrintBundleZip()
    {
        if (_handle == 0) return null;
        if (!MerchFfi.merch_export_print_bundle_zip(_handle, out nint ptr, out nuint len))
        {
            LastError = "送印打包 ZIP 导出失败。";
            return null;
        }
        return MerchFfi.TakeOwnedBytes(ptr, len);
    }

    public byte[]? ExportPrintPdf(bool cmyk)
    {
        if (_handle == 0) return null;
        if (!MerchFfi.merch_export_print_pdf(_handle, cmyk, out nint ptr, out nuint len))
        {
            LastError = "PDF 导出失败。";
            return null;
        }
        return MerchFfi.TakeOwnedBytes(ptr, len);
    }

    public byte[]? ExportPrintPsd(bool cmyk)
    {
        if (_handle == 0) return null;
        if (!MerchFfi.merch_export_print_psd(_handle, cmyk, out nint ptr, out nuint len))
        {
            LastError = "PSD 导出失败。";
            return null;
        }
        return MerchFfi.TakeOwnedBytes(ptr, len);
    }

    public string GetDeliveryFilename(string kind)
    {
        if (_handle == 0) return $"saier-{State.Spec.Id}-{kind}";
        return MerchFfi.TakeOwnedString(MerchFfi.merch_copy_delivery_filename(_handle, kind));
    }

    public void SetBleedFill(string mode) => DispatchJson(w =>
    {
        w.WriteString("cmd", "set_bleed_fill");
        w.WriteString("mode", mode);
    });

    public float[] SynthesizeSoundtrackPcm()
    {
        lock (_handleLock)
        {
            if (_handle == 0) return [];
            if (!MerchFfi.merch_synthesize_soundtrack_pcm(_handle, out nint ptr, out nuint len) || ptr == 0 || len == 0)
            {
                return [];
            }
            try
            {
                var result = new float[(int)len];
                Marshal.Copy(ptr, result, 0, result.Length);
                return result;
            }
            finally
            {
                MerchFfi.merch_free_f32(ptr, len);
            }
        }
    }

    public byte[]? RenderMotionFrameRgba(double timeSecs, uint width, uint height)
    {
        lock (_handleLock)
        {
            if (_handle == 0) return null;
            if (!MerchFfi.merch_render_motion_frame_rgba(_handle, timeSecs, width, height, out nint ptr, out nuint len, out _))
            {
                return null;
            }
            return MerchFfi.TakeOwnedBytes(ptr, len);
        }
    }

    public byte[]? RenderTurntableFrameRgba(double phase, uint width, uint height)
    {
        lock (_handleLock)
        {
            if (_handle == 0) return null;
            if (!MerchFfi.merch_render_turntable_frame_rgba(_handle, phase, width, height, out nint ptr, out nuint len))
            {
                return null;
            }
            return MerchFfi.TakeOwnedBytes(ptr, len);
        }
    }

    public byte[]? SaveProjectBytes()
    {
        if (_handle == 0) return null;
        if (!MerchFfi.merch_save_project_bytes(_handle, out nint ptr, out nuint len))
        {
            LastError = "工程保存失败。";
            return null;
        }
        return MerchFfi.TakeOwnedBytes(ptr, len);
    }

    public unsafe bool LoadProjectBytes(byte[] bytes)
    {
        if (_handle == 0 || bytes.Length == 0) return false;
        bool ok;
        fixed (byte* ptr = bytes)
        {
            ok = MerchFfi.merch_load_project_bytes(_handle, ptr, (nuint)bytes.Length);
        }
        if (ok && ReadState() is { } next)
        {
            IsDemoMode = false;
            State = next;
            StateChanged?.Invoke();
            NeedsRedraw?.Invoke();
        }
        else
        {
            LastError = "工程文件损坏或格式不兼容。";
        }
        return ok;
    }

    private void UploadBuiltInDemoArtwork()
    {
        const uint w = 256;
        const uint h = 256;
        var rgba = new byte[w * h * 4];
        for (int y = 0; y < h; y++)
        {
            for (int x = 0; x < w; x++)
            {
                double fx = x / (double)(w - 1);
                double fy = y / (double)(h - 1);
                double r = 0.56 * (1 - fy) + 0.96 * fy;
                double g = 0.78 * (1 - fy) + 0.78 * fy;
                double b = 0.96 * (1 - fy) + 0.86 * fy;
                double dx = fx - 0.5;
                double dy = fy - 0.48;
                if (Math.Sqrt(dx * dx + dy * dy) < 0.24)
                {
                    r = r * 0.35 + 0.65;
                    g = g * 0.35 + 0.98 * 0.65;
                    b = b * 0.35 + 0.99 * 0.65;
                }
                int off = (y * (int)w + x) * 4;
                rgba[off] = (byte)Math.Round(Math.Clamp(r, 0, 1) * 255);
                rgba[off + 1] = (byte)Math.Round(Math.Clamp(g, 0, 1) * 255);
                rgba[off + 2] = (byte)Math.Round(Math.Clamp(b, 0, 1) * 255);
                rgba[off + 3] = 255;
            }
        }
        _ = SetArtworkRgbaInternal(rgba, w, h, "saier-demo.png", markUserImport: false);
    }

    public MerchSession CreateHeadlessCloneForExport()
    {
        lock (_handleLock)
        {
            byte[]? projectBytes = SaveProjectBytes();
            string theme = State.Theme;
            bool softProof = State.SoftProof;
            var motion = new MerchMotionPrefs
            {
                Action = State.Motion.Action,
                Cutout = State.Motion.Cutout,
                VideoShape = State.Motion.VideoShape,
            };
            var turntable = new MerchTurntablePrefs
            {
                Preset = State.Turntable.Preset,
                Speed = State.Turntable.Speed,
                VideoShape = State.Turntable.VideoShape,
            };
            float yaw = State.CameraYaw;
            float pitch = State.CameraPitch;
            float zoom = State.Zoom;
            var clone = new MerchSession();
            if (projectBytes is not null && projectBytes.Length > 0)
            {
                _ = clone.LoadProjectBytes(projectBytes);
            }
            clone.SetTheme(theme);
            clone.SetSoftProof(softProof);
            clone.SetMotion(motion);
            clone.SetTurntable(turntable, autoplay: false);
            clone.SetCamera(yaw, pitch, zoom);
            return clone;
        }
    }
    public int LoadedDemoSampleCount => _demoSamples.Count;
    public IReadOnlyList<string> LoadedDemoSampleNames => [.. _demoSamples.Values.Select(s => s.Name)];

    public void Dispose()
    {
        lock (_handleLock)
        {
            DetachSurface();
            if (_handle != 0)
            {
                MerchFfi.merch_engine_destroy(_handle);
                _handle = 0;
            }
        }
    }
}
