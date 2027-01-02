import type { BlendMode, BuiltinBrushPresetId, MemoryRiskLevel } from '@saier/core'
import type { BrushMarketplaceLabels, BrushStudioLabels } from '@saier/vue'
import type { SitePainterCommand, SitePainterCommandCategory } from '~/types/painter-app'
import { computed, shallowRef } from 'vue'

export const SITE_LOCALE_OPTIONS = [
  {
    code: 'en',
    label: 'English',
    shortLabel: 'EN',
    htmlLang: 'en',
  },
  {
    code: 'zh',
    label: '中文',
    shortLabel: '中',
    htmlLang: 'zh-CN',
  },
] as const

export type SiteLocale = typeof SITE_LOCALE_OPTIONS[number]['code']
export type SiteLocaleOption = typeof SITE_LOCALE_OPTIONS[number]

interface SiteMessages {
  appName: string
  tagline: string
  language: string
  exportPreview: string
  closePreview: string
  loading: string
  notices: {
    close: string
    projectDraftClearFailed: string
    projectDraftReadFailed: string
    projectDraftRestoreFailed: string
    projectDraftSaveFailed: string
    brushPresetMissingEngine: string
    brushPresetRequiresSampler: string
    brushPresetUnavailable: string
    brushImportFailed: string
    brushImportInvalidAbr: string
    brushImportInvalidMyPaint: string
    brushImportInvalidPngCard: string
    brushImportInvalidSaierBrush: string
    brushImportSavedLocally: string
    brushImportSucceeded: string
    brushImportUnsupported: string
    brushImportUnsupportedSai: string
    brushShareLinkCopied: string
    brushPublishedToMarketplace: string
    brushMarketplacePrCopied: string
    projectImportFailed: string
    projectImportInvalidJson: string
    projectImportInvalidProject: string
    projectImportReadFailed: string
  }
  account: {
    checking: string
    error: string
    nativeApp: string
    openSettings: string
    signIn: string
    signedIn: string
    signingIn: string
  }
  about: {
    close: string
    copyright: string
    description: string
    license: string
    sourceCode: string
    title: string
    version: string
  }
  webPreviewBanner: {
    badge: string
    compareAction: string
    dismiss: string
    message: string
    title: string
  }
  clientGuide: {
    blenderBridgeLabel: string
    checksumsLink: string
    cliAndAddonsTitle: string
    close: string
    continueWeb: string
    copiedSha256: string
    copySha256: string
    directDownloadsTitle: string
    downloadCta: string
    downloadPageLink: string
    eyebrow: string
    firstLaunchTitle: string
    homepageLink: string
    linuxCliLabel: string
    loadingRelease: string
    macosGatekeeperTip: string
    macosLabel: string
    macosSubtitle: string
    manifestFallbackHint: string
    nativeColumn: string
    publishedAtLabel: string
    recommendedTag: string
    releasesLink: string
    rows: Array<{ feature: string, native: string, web: string }>
    summary: string
    title: string
    versionPrefix: string
    webColumn: string
    windowsCliLabel: string
    windowsLabel: string
    windowsSmartScreenTip: string
    windowsSubtitle: string
  }
  downloadPage: {
    allPlatformsTitle: string
    backToCanvas: string
    compareTitle: string
    developerSectionTitle: string
    docsLink: string
    eyebrow: string
    firstLaunchSubtitle: string
    firstLaunchTitle: string
    heroSubtitle: string
    heroTitle: string
    openWebPreview: string
    releaseNotesLink: string
    sha256Label: string
    title: string
  }
  activities: {
    close: string
    loadFailed: string
    loading: string
    unavailable: string
  }
  cloudFiles: {
    brushLibrary: string
    brushLibraryCount: string
    brushLibraryEmpty: string
    brushLibrarySync: string
    brushLibrarySynced: string
    disconnectFiles: string
    brushLibrarySyncing: string
    checkingQuota: string
    close: string
    confirmRemove: string
    deleting: string
    downloadFailed: string
    downloading: string
    empty: string
    finalizing: string
    invalidLibrary: string
    invalidProject: string
    load: string
    loading: string
    maxFileSize: string
    memberPlan: string
    name: string
    missingDatabase: string
    missingStorage: string
    normalPlan: string
    notAuthenticated: string
    quotaAvailable: string
    quotaExceeded: string
    quotaUsed: string
    recentFiles: string
    refresh: string
    renaming: string
    rename: string
    renameFailed: string
    remove: string
    reservationExpired: string
    saveRename: string
    signIn: string
    signInRequired: string
    size: string
    title: string
    tooLarge: string
    updated: string
    uploadCurrent: string
    uploading: string
  }
  cloudRooms: {
    backendGated: string
    backendUnavailable: string
    close: string
    copyFailed: string
    copyLink: string
    copySucceeded: string
    create: string
    createTitle: string
    creating: string
    driverEditor: string
    errorTitle: string
    forbidden: string
    invalidSnapshot: string
    join: string
    joinInput: string
    joinTitle: string
    joining: string
    leave: string
    members: string
    modeDriver: string
    modeMultiEditor: string
    modeViewer: string
    noEditorAvailable: string
    notAuthenticated: string
    owner: string
    ownerTools: string
    readOnly: string
    readOnlyBlocked: string
    readOnlyTitle: string
    revisionConflict: string
    roleEditor: string
    roleOwner: string
    roleViewer: string
    roomNotFound: string
    roomMode: string
    saveRoomMode: string
    setRoleEditor: string
    setRoleViewer: string
    share: string
    shareFailed: string
    shareLink: string
    shareTitle: string
    signIn: string
    status: string
    title: string
    tooLarge: string
  }
  menu: {
    file: string
    activities: string
    newCanvas: string
    openProject: string
    saveProject: string
    cloudSync: string
    cloudRoom: string
    brushStudio: string
    brushMarketplace: string
    importBrush: string
    openImage: string
    importImage: string
    exportPreview: string
    download: string
    replayViewer: string
    edit: string
    undo: string
    redo: string
    view: string
    zoomIn: string
    zoomOut: string
    language: string
    appearance: string
    themeSystem: string
    themeLight: string
    themeDark: string
    help: string
    downloadClient: string
    helpManual: string
    issueFeedback: string
    exportDiagnostics: string
    aboutSaier: string
    keyboardShortcuts: string
    filter: string
    repeatFilter: string
    adjustments: string
    invert: string
    grayscale: string
    blur: string
    gaussianBlur: string
    pixelate: string
    window: string
    showPanels: string
    showColorPanels: string
    collapsePanel: string
    detachPanel: string
    expandPanel: string
    hidePanel: string
    brushOptionsPanel: string
    operationPanel: string
    layerPanel: string
    navigatorPanel: string
    diagnosticsPanel: string
    colorWheelPanel: string
    colorPalettePanel: string
    rgbSlidersPanel: string
    tools: string
    brush: string
    eraser: string
    pan: string
    image: string
    selection: string
    recordingStart: string
    recordingStop: string
    recordingReplay: string
    recordingClear: string
    layers: string
    addLayer: string
    addGroup: string
    showActiveLayer: string
    moveActiveLayerUp: string
    moveActiveLayerDown: string
    removeActiveLayer: string
  }
  navigator: {
    empty: string
    panCanvas: string
    refresh: string
    resetView: string
    title: string
  }
  recording: {
    applyToCanvas: string
    appliedToCanvas: string
    closePreview: string
    emptyHint: string
    exportFailed: string
    exportLog: string
    importFailed: string
    importLog: string
    imported: string
    invalidLog: string
    skippedOpsSuffix: string
    pause: string
    play: string
    position: string
    previewActive: string
    reset: string
    speed: string
    step: string
  }
  shortcuts: {
    title: string
    search: string
    searchPlaceholder: string
    resetDefaults: string
    close: string
    category: string
    command: string
    shortcut: string
    noResults: string
    unassigned: string
    categories: Record<SitePainterCommandCategory, string>
    commands: Record<SitePainterCommand, string>
  }
  status: {
    ready: string
    tool: string
    layer: string
    noLayer: string
  }
  controls: {
    backgroundColor: string
    blue: string
    brush: string
    colorPicker: string
    eraser: string
    foregroundColor: string
    green: string
    hex: string
    hue: string
    image: string
    palette: string
    red: string
    selection: string
    saturation: string
    styleClassic: string
    styleDisc: string
    styleSquare: string
    value: string
    wheelStyle: string
    clear: string
    zoomIn: string
    zoomOut: string
    extract: string
    download: string
    undo: string
    redo: string
  }
  brushOptions: {
    advanced: string
    mixing: string
    pressure: string
    stabilizer: string
    size: string
    opacity: string
    spacing: string
    hardness: string
    flow: string
    smudge: string
    colorAmount: string
    dilution: string
    persistence: string
    wetEdge: string
    density: string
    paperTexture: string
    paperTextureStrength: string
    missingEngine: string
    requiresTileBackend: string
    unavailablePreset: string
    addBrush: string
    addGroup: string
    brushGroups: string
    brushPresets: string
    customBrush: string
    customGroupName: string
    groupLabels: Record<string, string>
    removeBrush: string
    removeGroup: string
    studioTitle: string
    marketplaceTitle: string
    presetLabels: Record<BuiltinBrushPresetId, string>
  }
  brushStudio: BrushStudioLabels
  brushMarketplace: BrushMarketplaceLabels
  memory: {
    browser: string
    diagnostics: string
    estimated: string
    event: string
    input: string
    inputDevice: string
    inputDrawing: string
    inputNo: string
    inputPressure: string
    inputSamples: string
    inputTilt: string
    inputYes: string
    status: string
    surface: string
    total: string
    undo: string
    unavailable: string
    risk: Record<MemoryRiskLevel, string>
  }
  documents: {
    tabs: string
    newCanvas: string
    closeDocument: string
    title: string
    name: string
    width: string
    height: string
    preset: string
    custom: string
    preview: string
    aspectRatio: string
    create: string
    cancel: string
    size: string
    invalidSize: string
    unsavedChangesTitle: string
    unsavedChangesConfirm: string
    discardChanges: string
    defaultName: string
    draftRecovery: {
      close: string
      discard: string
      file: string
      message: string
      restore: string
      size: string
      title: string
      updatedAt: string
      unknownName: string
    }
    presets: {
      square512: string
      square1024: string
      hd: string
      portrait: string
      a4: string
      large4096: string
    }
  }
  layers: {
    title: string
    addLayer: string
    addGroup: string
    hideLayer: string
    showLayer: string
    moveUp: string
    moveDown: string
    moveIn: string
    moveOut: string
    removeLayer: string
    ungroup: string
    collapseGroup: string
    expandGroup: string
    addMask: string
    removeMask: string
    enableMask: string
    disableMask: string
    paintContent: string
    paintMask: string
    defaultLayerName: string
    defaultGroupName: string
    blendModes: Record<BlendMode, string>
  }
}

const STORAGE_KEY = 'saier:locale'

const messages: Record<SiteLocale, SiteMessages> = {
  en: {
    appName: 'Saier',
    tagline: 'Online painting workspace',
    language: 'Language',
    exportPreview: 'Export preview',
    closePreview: 'Close preview',
    loading: 'Loading painter...',
    about: {
      close: 'Close',
      copyright: 'Copyright © 2023–present YunYouJun',
      description: 'An elegant online painting workspace powered by PixiJS.',
      license: 'Open source under the MPL-2.0 license.',
      sourceCode: 'View source code',
      title: 'About Saier',
      version: 'Version',
    },
    webPreviewBanner: {
      badge: 'Web Preview · Get Native App',
      compareAction: 'Compare & Download Client',
      dismiss: 'Dismiss preview notice',
      message: 'Web edition is still in active preview iteration (not yet publicly launched). Download the Native Desktop Client (Rust + wgpu) for the best FPS, tablet latency, and full studio toolkit.',
      title: 'Web Preview Stage',
    },
    clientGuide: {
      blenderBridgeLabel: 'Blender 5.2 Bridge',
      checksumsLink: 'SHA256SUMS.txt',
      cliAndAddonsTitle: 'CLI / MCP Server & Blender Bridge',
      close: 'Close',
      continueWeb: 'Continue Web Preview',
      copiedSha256: 'SHA-256 copied',
      copySha256: 'Copy SHA-256',
      directDownloadsTitle: 'Direct Native Downloads',
      downloadCta: 'Download Client (macOS / Windows)',
      downloadPageLink: 'All Platforms & Checksums',
      eyebrow: 'Iterative Web Preview vs. Native Saier Studio',
      firstLaunchTitle: 'First-launch & Gatekeeper notes',
      homepageLink: 'Official Homepage',
      linuxCliLabel: 'Linux x64 CLI / MCP',
      loadingRelease: 'Fetching latest release manifest…',
      macosGatekeeperTip: 'macOS: Apple-notarized releases open directly. For unsigned preview builds, right-click Saier.app → Open, or allow it in System Settings → Privacy & Security → Open Anyway.',
      macosLabel: 'macOS (Apple Silicon)',
      macosSubtitle: 'Native SwiftUI + Metal Saier.app (Apple Silicon · macOS 15+)',
      manifestFallbackHint: 'Could not load the live release manifest right now. Use the official download page or GitHub Releases below.',
      nativeColumn: 'Saier Studio Native (Recommended)',
      publishedAtLabel: 'Published',
      recommendedTag: 'Recommended',
      releasesLink: 'GitHub Releases',
      rows: [
        {
          feature: 'Footprint & Startup',
          native: 'macOS .dmg ~9.6 MB / Windows self-contained WinUI 3 + DX12 / CLI ~4 MB — zero Electron/Chromium bloat',
          web: 'Zero install — opens directly in the browser',
        },
        {
          feature: 'Native MCP AI',
          native: 'Built-in saier-studio mcp-stdio (22 native tools) for Claude / Cursor / Codex; MVCC shadow-branch split review & single-step undo',
          web: 'Browser collaboration & cloud rooms (no local stdio MCP server)',
        },
        {
          feature: 'Rendering & FPS',
          native: 'Rust + wgpu Metal / DX12 GPU tile compute (macOS native SwiftUI/Metal & Windows WinUI 3/DX12), 120+ FPS low latency',
          web: 'Browser PixiJS / WebGL (sandboxed memory & JS main-thread caps)',
        },
        {
          feature: 'Pen & Stabilizer',
          native: 'Direct hardware tablet pressure/tilt, SAI2 dual stabilizer & zero browser throttling',
          web: 'Web PointerEvents (depends on browser pointer cadence)',
        },
        {
          feature: 'Pro Painting Tools',
          native: 'Liquify, 4×4 Mesh Warp, Tone Curves, Reference Window, Cel Animation + Onion Skin, Blender 5.2 Live Bridge, Timelapse MP4/MOV',
          web: 'Core raster/vector layers, cloud rooms & quick browser sketching',
        },
        {
          feature: 'Files & Autosave',
          native: 'SQLite .saier 60s autosave & crash recovery, PSD groups/masks, multi-tab workspace, offline JPEG/PNG/MP4',
          web: 'Browser IndexedDB local draft + JSON/PNG export',
        },
        {
          feature: 'Print & Merch Templates',
          native: '21 shared presets (badges, books w/ spine, standees, cards), live trim mask, CMYK soft-proof pairing & export-safe guides',
          web: '21 built-in presets with SVG guides, transparent checkerboard & non-destructive CMYK preview',
        },
      ],
      summary: 'Saier Studio (Rust + wgpu) is our flagship native desktop app (~9 MB); the Web edition runs on a separate PixiJS v8 browser engine & open-source SDK for instant trials, watermark tools, and cloud rooms. Download the native installer below for full illustration workflows.',
      title: 'Web Preview vs. Native Desktop Client',
      versionPrefix: 'Latest release',
      webColumn: 'Web Preview (Iterating)',
      windowsCliLabel: 'Windows x64 CLI / MCP',
      windowsLabel: 'Windows (x86_64)',
      windowsSmartScreenTip: 'Windows 0.4.0 has no embedded publisher signature. Follow the code signing policy to verify downloads. Extract the entire portable ZIP into one folder before running SaierWin.exe.',
      windowsSubtitle: 'Native WinUI 3 + DX12 installer / self-contained portable ZIP',
    },
    downloadPage: {
      allPlatformsTitle: 'Desktop Clients',
      backToCanvas: 'Back to Web Studio',
      compareTitle: 'Native Desktop vs. Web Preview',
      developerSectionTitle: 'Headless CLI / MCP Server & Blender Bridge',
      docsLink: 'Documentation',
      eyebrow: 'Saier Studio Native Desktop & CLI',
      firstLaunchSubtitle: 'Current MVP builds are unsigned; follow these steps on first open.',
      firstLaunchTitle: 'First-Launch Notes',
      heroSubtitle: 'Ultra-lightweight pure-Rust desktop engine (macOS ~9.6 MB .dmg, self-contained Windows WinUI 3 + DX12, zero Electron) with built-in 22-tool MCP AI collaboration (saier-studio mcp-stdio), wgpu GPU tile compute, SQLite .saier 60s autosave, timelapse MP4/MOV export & Blender 5.2 bridge.',
      heroTitle: 'Download Saier Studio',
      openWebPreview: 'Launch Web Preview',
      releaseNotesLink: 'Release Notes on GitHub',
      sha256Label: 'SHA-256',
      title: 'Download Native Client · Saier',
    },
    notices: {
      close: 'Dismiss',
      projectDraftClearFailed: 'Could not discard the local draft.',
      projectDraftReadFailed: 'Could not read the local draft.',
      projectDraftRestoreFailed: 'Could not restore the local draft.',
      projectDraftSaveFailed: 'Could not save the local draft.',
      brushPresetMissingEngine: 'The external brush engine for this preset is not loaded.',
      brushPresetRequiresSampler: 'This brush needs surface sampling. Switch to the tiled backend to use smudge and watercolor presets.',
      brushPresetUnavailable: 'Brush unavailable',
      brushImportFailed: 'Could not import this brush.',
      brushImportInvalidAbr: 'Could not extract sampled grayscale tips from this .abr file.',
      brushImportInvalidMyPaint: 'This .myb file does not look like a MyPaint brush preset.',
      brushImportInvalidPngCard: 'This PNG image does not contain embedded Saier brush data.',
      brushImportInvalidSaierBrush: 'This .saierbrush package file is invalid or corrupted.',
      brushImportSavedLocally: 'Brush imported locally. Cloud sync failed.',
      brushImportSucceeded: 'Brush imported',
      brushImportUnsupported: 'Import a .saierbrush, .myb, .abr, or Saier Share Card .png file.',
      brushImportUnsupportedSai: 'SAI brush presets are not an open import format yet. Import .saierbrush, .myb, or .abr for now.',
      brushShareLinkCopied: 'Live trial link copied to clipboard.',
      brushPublishedToMarketplace: 'Brush published to open plaza',
      brushMarketplacePrCopied: 'Catalog PR JSON copied to clipboard.',
      projectImportFailed: 'Could not open this project.',
      projectImportInvalidJson: 'The selected file is not valid JSON.',
      projectImportInvalidProject: 'The JSON file is not a valid Saier project.',
      projectImportReadFailed: 'Could not read the selected file.',
    },
    account: {
      checking: 'Syncing',
      error: 'Account error',
      nativeApp: 'YunLeFun app',
      openSettings: 'Open YunLeFun account settings',
      signIn: 'Sign in',
      signedIn: 'Signed in',
      signingIn: 'Signing in',
    },
    activities: {
      close: 'Close activity',
      loadFailed: 'Could not load this Activity. Try again later.',
      loading: 'Loading Activity...',
      unavailable: 'This Activity plugin is unavailable.',
    },
    cloudFiles: {
      brushLibrary: 'Brush library',
      brushLibraryCount: 'Brushes',
      brushLibraryEmpty: 'No synced custom brushes',
      brushLibrarySync: 'Sync brushes',
      brushLibrarySynced: 'Last synced',
      disconnectFiles: 'Disconnect file account',
      brushLibrarySyncing: 'Syncing brushes...',
      checkingQuota: 'Checking storage...',
      close: 'Close',
      confirmRemove: 'Delete this cloud file?',
      deleting: 'Deleting...',
      downloadFailed: 'Failed to download cloud file.',
      downloading: 'Loading...',
      empty: 'No cloud files yet',
      finalizing: 'Finalizing...',
      invalidLibrary: 'This cloud file is not a valid Saier brush library.',
      invalidProject: 'This cloud file is not a valid Saier project.',
      load: 'Load',
      loading: 'Loading files...',
      maxFileSize: 'File limit',
      memberPlan: 'Member storage',
      name: 'Name',
      missingDatabase: 'Cloud file index is not available. Check the cloud storage service status.',
      missingStorage: 'Cloud storage is not available. Check your storage.yunle.fun connection and permissions.',
      normalPlan: 'Free storage',
      notAuthenticated: 'Sign in with YunLeFun to sync files.',
      quotaAvailable: 'Available',
      quotaExceeded: 'Not enough YunLeFun cloud storage for this upload.',
      quotaUsed: 'Used',
      recentFiles: 'Recent files',
      refresh: 'Refresh',
      renaming: 'Renaming...',
      rename: 'Rename',
      renameFailed: 'Failed to rename cloud file.',
      remove: 'Delete',
      reservationExpired: 'The upload reservation expired. Please try again.',
      saveRename: 'Save name',
      signIn: 'Sign in',
      signInRequired: 'Sign in with YunLeFun to use shared cloud storage.',
      size: 'Size',
      title: 'Cloud sync',
      tooLarge: 'The project exceeds the single-file upload limit.',
      updated: 'Updated',
      uploadCurrent: 'Upload current',
      uploading: 'Uploading...',
    },
    cloudRooms: {
      backendGated: 'Requires the cloud rooms HTTP service (NUXT_PUBLIC_SAIER_ROOMS_API). The UI is wired, but real sharing depends on backend deployment.',
      backendUnavailable: 'Cloud room service is not configured or unavailable.',
      close: 'Close',
      copyFailed: 'Could not copy the room link.',
      copyLink: 'Copy link',
      copySucceeded: 'Room link copied',
      create: 'Create room',
      createTitle: 'Create from current canvas',
      creating: 'Creating room...',
      driverEditor: 'Driver editor',
      errorTitle: 'Cloud room error',
      forbidden: 'You do not have access to this room.',
      invalidSnapshot: 'The room snapshot is not a valid Saier project.',
      join: 'Join room',
      joinInput: 'Room link or ID',
      joinTitle: 'Join shared room',
      joining: 'Joining room...',
      leave: 'Leave room',
      members: 'Members',
      modeDriver: 'Driver',
      modeMultiEditor: 'Multi-editor',
      modeViewer: 'Viewer',
      noEditorAvailable: 'Promote a member to editor before using driver mode.',
      notAuthenticated: 'Sign in with YunLeFun to use cloud rooms.',
      owner: 'Owner',
      ownerTools: 'Owner controls',
      readOnly: 'Read-only',
      readOnlyBlocked: 'This shared room is read-only. Download or save a copy before editing.',
      readOnlyTitle: 'Room is read-only',
      revisionConflict: 'The room changed remotely. Sync finished; try the command again.',
      roleEditor: 'Editor',
      roleOwner: 'Owner',
      roleViewer: 'Viewer',
      roomNotFound: 'Room not found or the invite link expired.',
      roomMode: 'Room mode',
      saveRoomMode: 'Save mode',
      setRoleEditor: 'Set as editor',
      setRoleViewer: 'Set as viewer',
      share: 'Share',
      shareFailed: 'Could not share this room link.',
      shareLink: 'Share link',
      shareTitle: 'Saier shared canvas',
      signIn: 'Sign in',
      status: 'Room active',
      title: 'Cloud room',
      tooLarge: 'The project is larger than the room snapshot limit.',
    },
    menu: {
      file: 'File',
      activities: 'Activities',
      newCanvas: 'New canvas',
      openProject: 'Open project',
      saveProject: 'Save project',
      cloudSync: 'Cloud sync...',
      cloudRoom: 'Cloud room...',
      brushStudio: 'Brush Studio...',
      brushMarketplace: 'Brush Marketplace...',
      importBrush: 'Import brush...',
      openImage: 'Open image…',
      importImage: 'Place image as layer…',
      exportPreview: 'Preview export',
      download: 'Export image…',
      replayViewer: 'Trajectory replay viewer…',
      edit: 'Edit',
      undo: 'Undo',
      redo: 'Redo',
      view: 'View',
      zoomIn: 'Zoom in',
      zoomOut: 'Zoom out',
      language: 'Language',
      appearance: 'Appearance',
      themeSystem: 'Follow system',
      themeLight: 'Light',
      themeDark: 'Dark',
      help: 'Help',
      downloadClient: 'Download Native Client...',
      helpManual: 'Help manual',
      issueFeedback: 'Feedback & Support',
      exportDiagnostics: 'Export Diagnostics Log',
      aboutSaier: 'About Saier...',
      keyboardShortcuts: 'Keyboard Shortcuts...',
      filter: 'Filter',
      repeatFilter: 'Repeat filter',
      adjustments: 'Adjustments',
      invert: 'Invert',
      grayscale: 'Grayscale',
      blur: 'Blur',
      gaussianBlur: 'Gaussian blur...',
      pixelate: 'Pixelate...',
      window: 'Window',
      showPanels: 'Show panels',
      showColorPanels: 'Show color panels',
      collapsePanel: 'Collapse panel',
      detachPanel: 'Detach panel',
      expandPanel: 'Expand panel',
      hidePanel: 'Hide panel',
      brushOptionsPanel: 'Brush options',
      operationPanel: 'Controls',
      layerPanel: 'Layers',
      navigatorPanel: 'Navigator',
      diagnosticsPanel: 'Diagnostics',
      colorWheelPanel: 'Color wheel',
      colorPalettePanel: 'Palette',
      rgbSlidersPanel: 'RGB sliders',
      tools: 'Tools',
      brush: 'Brush',
      eraser: 'Eraser',
      pan: 'Pan',
      image: 'Image',
      selection: 'Selection',
      recordingStart: 'Start stroke recording',
      recordingStop: 'Stop stroke recording',
      recordingReplay: 'Replay last stroke',
      recordingClear: 'Clear recorded strokes',
      layers: 'Layers',
      addLayer: 'New layer',
      addGroup: 'New group',
      showActiveLayer: 'Show active layer',
      moveActiveLayerUp: 'Move active layer up',
      moveActiveLayerDown: 'Move active layer down',
      removeActiveLayer: 'Delete active layer',
    },
    navigator: {
      empty: 'No preview',
      panCanvas: 'Pan canvas',
      refresh: 'Refresh preview',
      resetView: 'Reset view',
      title: 'Navigator',
    },
    recording: {
      applyToCanvas: 'Redraw to canvas',
      appliedToCanvas: 'Trajectory redrawn onto canvas',
      closePreview: 'Close replay preview',
      emptyHint: 'Start recording, then draw to create a replay',
      exportFailed: 'Could not export the trajectory JSON.',
      exportLog: 'Export trajectory JSON',
      importFailed: 'Could not import this trajectory JSON.',
      importLog: 'Import trajectory JSON',
      imported: 'Trajectory imported',
      invalidLog: 'The selected file is not a valid Saier trajectory JSON (saier.trajectory.v1).',
      skippedOpsSuffix: 'native-only ops skipped',
      pause: 'Pause replay',
      play: 'Play replay',
      position: 'Replay position',
      previewActive: 'Replay preview · original canvas is unchanged',
      reset: 'Reset replay position',
      speed: 'Replay speed',
      step: 'Step replay',
    },
    shortcuts: {
      title: 'Keyboard Shortcuts',
      search: 'Search',
      searchPlaceholder: 'Search commands',
      resetDefaults: 'Reset defaults',
      close: 'Close',
      category: 'Category',
      command: 'Command',
      shortcut: 'Shortcut',
      noResults: 'No shortcuts found',
      unassigned: 'Unassigned',
      categories: {
        app: 'App',
        brush: 'Brush',
        edit: 'Edit',
        file: 'File',
        filter: 'Filter',
        layers: 'Layers',
        recording: 'Recording',
        selection: 'Selection',
        tools: 'Tools',
        view: 'View',
      },
      commands: {
        'app:keyboard-shortcuts': 'Keyboard Shortcuts',
        'brush:size-down': 'Decrease brush size',
        'brush:size-up': 'Increase brush size',
        'brush:open-studio': 'Open Brush Studio',
        'brush:open-marketplace': 'Open Brush Marketplace',
        'edit:redo': 'Redo',
        'edit:undo': 'Undo',
        'file:download': 'Export image…',
        'file:cloud-room': 'Cloud room',
        'file:cloud-sync': 'Cloud sync',
        'file:export-preview': 'Preview export',
        'file:import-brush': 'Import brush',
        'file:open-image': 'Open image',
        'file:import-image': 'Place image as layer',
        'file:new': 'New canvas',
        'file:open-project': 'Open project',
        'file:save-project': 'Save project',
        'filter:grayscale': 'Grayscale',
        'filter:invert': 'Invert',
        'filter:repeat': 'Repeat filter',
        'layer:add': 'New layer',
        'layer:add-group': 'New layer group',
        'layer:move-down': 'Move active layer down',
        'layer:move-up': 'Move active layer up',
        'layer:remove': 'Delete active layer',
        'recording:toggle': 'Toggle stroke recording',
        'recording:replay-last': 'Replay last stroke',
        'recording:clear': 'Clear recorded strokes',
        'recording:export-log': 'Export trajectory JSON',
        'recording:import-log': 'Import trajectory JSON',
        'recording:apply-to-canvas': 'Redraw trajectory to canvas',
        'recording:pause': 'Pause replay',
        'recording:play': 'Play replay',
        'recording:close-preview': 'Close replay preview',
        'recording:seek-start': 'Reset replay position',
        'recording:step-forward': 'Step replay',
        'selection:cancel': 'Cancel selection',
        'tool:brush': 'Brush',
        'tool:drag': 'Pan',
        'tool:eraser': 'Eraser',
        'tool:image': 'Image',
        'tool:selection': 'Selection',
        'view:reset': 'Reset view',
        'view:zoom-in': 'Zoom in',
        'view:zoom-out': 'Zoom out',
      },
    },
    status: {
      ready: 'Ready',
      tool: 'Tool',
      layer: 'Layer',
      noLayer: 'No layer',
    },
    controls: {
      backgroundColor: 'Background color',
      blue: 'Blue',
      brush: 'Brush',
      colorPicker: 'Color picker',
      eraser: 'Eraser',
      foregroundColor: 'Brush color',
      green: 'Green',
      hex: 'Hex',
      hue: 'Hue',
      image: 'Import image',
      palette: 'Palette',
      red: 'Red',
      selection: 'Selection',
      saturation: 'Saturation',
      styleClassic: 'Classic',
      styleDisc: 'Disc',
      styleSquare: 'Square',
      value: 'Value',
      wheelStyle: 'Color wheel style',
      clear: 'Clear',
      zoomIn: 'Zoom in',
      zoomOut: 'Zoom out',
      extract: 'Preview export',
      download: 'Download',
      undo: 'Undo',
      redo: 'Redo',
    },
    brushOptions: {
      advanced: 'Brush dynamics',
      mixing: 'Color mixing',
      pressure: 'Pressure',
      stabilizer: 'Stabilizer',
      size: 'Size',
      opacity: 'Opacity',
      spacing: 'Spacing',
      hardness: 'Hard',
      flow: 'Flow',
      smudge: 'Pickup',
      colorAmount: 'Color',
      dilution: 'Dilution',
      persistence: 'Persistence',
      wetEdge: 'Wet edge',
      density: 'Density',
      paperTexture: 'Paper',
      paperTextureStrength: 'Grain',
      missingEngine: 'External brush engine is not loaded',
      requiresTileBackend: 'Requires tiled backend',
      unavailablePreset: 'Preset unavailable',
      addBrush: 'Save current brush',
      addGroup: 'New brush group',
      brushGroups: 'Brush groups',
      brushPresets: 'Brush presets',
      customBrush: 'Custom',
      customGroupName: 'Custom Group',
      groupLabels: {
        Sketching: 'Sketching',
        Inking: 'Inking',
        Painting: 'Painting',
        Blending: 'Blending',
        Texture: 'Texture',
      },
      removeBrush: 'Remove custom brush',
      removeGroup: 'Remove brush group',
      studioTitle: 'Brush Studio',
      marketplaceTitle: 'Brush Marketplace',
      presetLabels: {
        'pen': 'Pen',
        'pencil': 'Pencil',
        'marker': 'Marker',
        'airbrush': 'Airbrush',
        'calligraphy': 'Calligraphy',
        'smudge': 'Smudge',
        'blender': 'Blender',
        'watercolor': 'Watercolor',
        'flat-oil': 'Flat Oil',
        'charcoal': 'Charcoal',
        'foliage-scatter': 'Foliage Scatter',
      },
    },
    memory: {
      browser: 'Browser',
      diagnostics: 'Diagnostics',
      estimated: 'estimated',
      event: 'Event',
      input: 'Input',
      inputDevice: 'Device',
      inputDrawing: 'Drawing',
      inputNo: 'No',
      inputPressure: 'Pressure',
      inputSamples: 'Samples / coalesced',
      inputTilt: 'Tilt / twist',
      inputYes: 'Yes',
      status: 'Memory',
      surface: 'Surface',
      total: 'Estimated',
      undo: 'Undo',
      unavailable: 'Unavailable',
      risk: {
        normal: 'Normal',
        watch: 'Watch',
        high: 'High',
      },
    },
    documents: {
      tabs: 'Files',
      newCanvas: 'New canvas',
      closeDocument: 'Close file',
      title: 'New canvas',
      name: 'Name',
      width: 'Width',
      height: 'Height',
      preset: 'Preset',
      custom: 'Custom',
      preview: 'Canvas preview',
      aspectRatio: 'Ratio',
      create: 'Create',
      cancel: 'Cancel',
      size: 'Size',
      invalidSize: 'Use whole pixels from 64 to 8192.',
      unsavedChangesTitle: 'Unsaved changes',
      unsavedChangesConfirm: 'This file has unsaved changes. Discard them?',
      discardChanges: 'Discard',
      defaultName: 'Canvas',
      draftRecovery: {
        close: 'Discard draft',
        discard: 'Discard draft',
        file: 'File',
        message: 'A browser draft was found from your last session.',
        restore: 'Restore draft',
        size: 'Canvas',
        title: 'Recover unsaved work',
        updatedAt: 'Saved',
        unknownName: 'Untitled draft',
      },
      presets: {
        square512: 'Square 512',
        square1024: 'Square 1024',
        hd: 'HD 16:9',
        portrait: 'Portrait 9:16',
        a4: 'A4 300dpi',
        large4096: 'Large 4096',
      },
    },
    layers: {
      title: 'Layers',
      addLayer: 'Add layer',
      addGroup: 'Add group',
      hideLayer: 'Hide layer',
      showLayer: 'Show layer',
      moveUp: 'Move up',
      moveDown: 'Move down',
      moveIn: 'Move into group below',
      moveOut: 'Move out of group',
      removeLayer: 'Remove layer',
      ungroup: 'Ungroup',
      collapseGroup: 'Collapse group',
      expandGroup: 'Expand group',
      addMask: 'Add layer mask',
      removeMask: 'Remove layer mask',
      enableMask: 'Enable layer mask',
      disableMask: 'Disable layer mask',
      paintContent: 'Paint layer content',
      paintMask: 'Paint layer mask',
      defaultLayerName: 'Layer',
      defaultGroupName: 'Group',
      blendModes: {
        normal: 'Normal',
        multiply: 'Multiply',
        screen: 'Screen',
        overlay: 'Overlay',
        darken: 'Darken',
        lighten: 'Lighten',
        add: 'Add',
      },
    },
    brushStudio: {
      title: 'Brush Studio',
      close: 'Close',
      tabShape: 'Shape & Tip',
      tabDynamics: 'Dynamics',
      tabGrain: 'Grain & Mix',
      tabShare: 'About & Share',
      tipShape: 'Brush Tip',
      uploadTipImage: 'Upload Tip PNG',
      invertTip: 'Invert uploaded grayscale',
      roundness: 'Roundness',
      rotation: 'Rotation',
      angleFollow: 'Rotate along stroke',
      hardness: 'Hardness',
      size: 'Size',
      opacity: 'Opacity',
      spacing: 'Spacing',
      scatter: 'Scatter',
      scatterAlong: 'Along scatter',
      sizeJitter: 'Size jitter',
      opacityJitter: 'Opacity jitter',
      angleJitter: 'Angle jitter',
      hueJitter: 'Hue jitter',
      taperIn: 'Taper in',
      taperOut: 'Taper out',
      flow: 'Flow',
      pressureCurve: 'Pressure curve',
      engine: 'Engine',
      paperTexture: 'Paper grain',
      paperNone: 'None',
      paperStrength: 'Grain strength',
      paperScale: 'Grain scale',
      uploadPaperImage: 'Upload Grain PNG',
      smudge: 'Pickup',
      colorAmount: 'Color amount',
      dilution: 'Dilution',
      persistence: 'Persistence',
      wetEdge: 'Wet edge',
      density: 'Density',
      name: 'Name',
      group: 'Group',
      description: 'Description',
      tags: 'Tags (comma separated)',
      authorName: 'Author',
      authorHandle: 'Handle / URL',
      authorSupportUrl: 'Support / Tip URL (Afdian / Ko-fi / Gumroad / BOOTH)',
      license: 'Open-source license',
      remixedFrom: 'Remixed from',
      exportPackage: 'Export .saierbrush',
      exportShareCard: 'Share Card PNG',
      copyTryLink: 'Copy Live Trial Link',
      publishMarketplace: 'Publish to Plaza',
      padTitle: 'Interactive Trial Pad',
      padHint: 'Draw here with pen or mouse to test pressure, scatter & mixing',
      padClear: 'Clear',
      padLight: 'Light',
      padDark: 'Dark',
      reset: 'Reset',
      saveNew: 'Save as New',
      apply: 'Apply',
    },
    brushMarketplace: {
      title: 'Open-Source Brush Marketplace',
      close: 'Close',
      tabExplore: 'Explore Plaza',
      tabUpload: 'Share & Upload',
      tabOrders: 'Orders & Earnings',
      searchPlaceholder: 'Search brushes, authors, tags…',
      sortPopular: 'Popular',
      sortNewest: 'Newest',
      sortName: 'Name',
      allCategories: 'All',
      categoryLineart: 'Lineart',
      categorySketch: 'Sketch',
      categoryPainting: 'Painting',
      categoryWatercolor: 'Watercolor',
      categoryTexture: 'Texture',
      categoryFx: 'FX & Scatter',
      categoryCommunity: 'Community',
      allLicenses: 'All licenses',
      allEditions: 'All editions',
      editionFree: 'Free open-source',
      editionSample: 'Free sample (+ full pack)',
      editionPaid: 'Paid (Points)',
      sampleBadge: 'Sample',
      paidBadge: 'pts',
      ownedBadge: 'Owned',
      unlockFullPack: 'Unlock',
      installOwnedPack: 'Install Full',
      insufficientCoinsHint: 'Not enough points',
      topUpDeficitBtn: 'Top up',
      scopePurchased: 'Purchased',
      fullPackBtn: 'Full Pack',
      tryLive: 'Try Live',
      install: 'Install',
      installed: 'Installed',
      remix: 'Remix',
      downloads: 'installs',
      likes: 'likes',
      liveTrialTitle: 'Live Brush Trial',
      liveTrialClear: 'Clear',
      selectPresetLabel: 'Choose a custom brush to share',
      importFileLabel: 'Or import .saierbrush / .myb / .abr / Share PNG',
      categoryLabel: 'Category',
      descriptionLabel: 'Description',
      authorLabel: 'Author name',
      licenseLabel: 'Open-source license',
      distributionLabel: 'Edition',
      distributionFreeOption: 'Free open-source',
      distributionSampleOption: 'Free sample + Full pack link',
      fullPackUrlLabel: 'Full pack external URL (https://)',
      fullPackUrlPlaceholder: 'https://booth.pm/en/items/... or Gumroad / Afdian',
      fullPackLabelLabel: 'Full pack label (optional)',
      fullPackLabelPlaceholder: 'e.g. Full 18-brush oil set',
      supportLinksLabel: 'Creator support / store links (optional, 1 per line, max 4)',
      supportLinksHint: 'Supports Afdian, Ko-fi, Gumroad, BOOTH, Patreon, GitHub Sponsors, or HTTPS website.',
      invalidUrlHint: 'Only valid https:// URLs without credentials are allowed.',
      publishBtn: 'Publish to Plaza',
      downloadPackBtn: 'Download .saierbrush',
      shareCardBtn: 'Download Share Card PNG',
      copyLinkBtn: 'Copy Live Trial Link',
      copyPrJsonBtn: 'Copy Catalog PR JSON',
      emptyState: 'No matching brushes found.',
    },
  },
  zh: {
    appName: '云绘',
    tagline: '云乐坊旗下在线绘画工作台',
    language: '语言',
    exportPreview: '导出预览',
    closePreview: '关闭预览',
    loading: '画板加载中...',
    about: {
      close: '关闭',
      copyright: 'Copyright © 2023–至今 YunYouJun',
      description: '由 PixiJS 驱动的优雅在线绘画工作台。',
      license: '基于 MPL-2.0 许可协议开源。',
      sourceCode: '查看源代码',
      title: '关于 Saier',
      version: '版本',
    },
    webPreviewBanner: {
      badge: 'Web 迭代预览 · 推荐客户端',
      compareAction: '了解客户端区别 / 下载',
      dismiss: '收起预览提示',
      message: 'Web 版当前仍在持续迭代预览阶段（暂未正式公开）。追求最佳性能、低延迟压感与完整 SAI2/PSD 工作流，推荐下载原生桌面客户端。',
      title: 'Web 预览版提示',
    },
    clientGuide: {
      blenderBridgeLabel: 'Blender 5.2 实时桥接插件',
      checksumsLink: 'SHA256SUMS.txt 校验文件',
      cliAndAddonsTitle: '无头 CLI / MCP Server 与 Blender 扩展',
      close: '关闭',
      continueWeb: '继续体验 Web 预览版',
      copiedSha256: '已复制 SHA-256',
      copySha256: '复制 SHA-256',
      directDownloadsTitle: '原生客户端直链下载',
      downloadCta: '前往下载客户端 (macOS / Windows)',
      downloadPageLink: '完整下载页与校验信息',
      eyebrow: 'Web 迭代预览版 vs. Saier Studio 原生客户端',
      firstLaunchTitle: '首次启动与安全提示',
      homepageLink: '云乐坊应用主页',
      linuxCliLabel: 'Linux x64 CLI / MCP',
      loadingRelease: '正在获取最新版本清单…',
      macosGatekeeperTip: 'macOS：经 Apple 公证的正式版可直接打开；若下载的是未签名预览版且遇到 Gatekeeper 提示，请右键 Saier.app → 打开，或在「系统设置 → 隐私与安全性」点击「仍要打开」。',
      macosLabel: 'macOS (Apple Silicon)',
      macosSubtitle: '原生 SwiftUI + Metal 版 Saier.app（Apple Silicon · macOS 15+）',
      manifestFallbackHint: '暂未能加载实时版本清单，可通过下方官网主页或 GitHub Releases 下载安装包。',
      nativeColumn: 'Saier Studio 原生客户端（推荐 · 性能最佳）',
      publishedAtLabel: '发布时间',
      recommendedTag: '推荐当前系统',
      releasesLink: 'GitHub Releases 备选下载',
      rows: [
        {
          feature: '体积与启动',
          native: 'macOS .dmg ~9.6 MB / Windows 自包含 WinUI 3 + DX12 / CLI ~4 MB，零 Electron/Chromium 臃肿',
          web: '免安装 — 浏览器打开即用',
        },
        {
          feature: '原生 MCP AI 协绘',
          native: '内置 saier-studio mcp-stdio（22 个原生工具）直连 Claude / Cursor / Codex；MVCC 影子分支分屏验收与单步撤回',
          web: '支持云端共享房间互动（不提供本地 stdio MCP 服务）',
        },
        {
          feature: '渲染与流畅度',
          native: 'Rust + wgpu 原生 Metal / DX12 GPU 渲染（macOS SwiftUI/Metal & Windows WinUI 3/DX12），高刷低延迟',
          web: '浏览器 PixiJS / WebGL 预览引擎，受限于浏览器沙盒与 JS 主线程',
        },
        {
          feature: '数位板压感',
          native: '原生硬件压感与倾斜角直采 + SAI2 双模防抖，不掉帧不节流',
          web: '依赖浏览器 PointerEvent 上报频率',
        },
        {
          feature: '专业绘画功能',
          native: '液化、4×4 网格变形、色调曲线、参考图浮窗、逐帧动画洋葱皮、Blender 5.2 实时桥接、纯画布延时视频导出',
          web: '基础图层/笔刷、在线试画与协作房间预览体验',
        },
        {
          feature: '工程与安全性',
          native: '离线 .saier SQLite 工程与 60 秒自动恢复、多文档标签页、PSD 组与蒙版全兼容',
          web: '浏览器本地草稿（实验预览阶段）与基础 PNG 导出',
        },
        {
          feature: '制品模板与印刷辅助线',
          native: '共享 21 种预设（吧唧/本子书脊/立牌/纸品），实时成品遮罩、联动 CMYK 软打样且导出零污染',
          web: '内置同款 21 种预设、SVG 辅助线、透明底棋盘格与非破坏性 CMYK 预览',
        },
      ],
      summary: 'Saier Studio（Rust + wgpu）是主力桌面旗舰客户端（约 9 MB）；Web 版基于独立的 PixiJS v8 浏览器引擎与开源 SDK，主打免安装试画、快速水印与共享房间。正式长会话手绘创作推荐直接下载下方的原生客户端。',
      title: 'Web 版与原生客户端区别及下载指引',
      versionPrefix: '最新版本',
      webColumn: 'Web 迭代预览版（未正式公开）',
      windowsCliLabel: 'Windows x64 CLI / MCP',
      windowsLabel: 'Windows (x86_64)',
      windowsSmartScreenTip: 'Windows 0.4.0 暂未嵌入发布者签名。安装前请按签名政策核验下载文件。使用便携版时请将整个 ZIP 解压至同一目录后运行 SaierWin.exe。',
      windowsSubtitle: '原生 WinUI 3 + DX12 安装包 / 自包含便携压缩包',
    },
    downloadPage: {
      allPlatformsTitle: '桌面客户端下载',
      backToCanvas: '返回 Web 工作台',
      compareTitle: '原生桌面端 vs. Web 预览版',
      developerSectionTitle: '无头 CLI / MCP Server 与 Blender 桥接插件',
      docsLink: '使用文档',
      eyebrow: 'Saier Studio 原生桌面客户端 & CLI',
      firstLaunchSubtitle: '当前测试版尚未启用商业代码签名，首次打开请按以下说明放行。',
      firstLaunchTitle: '首次启动说明',
      heroSubtitle: '轻量级纯 Rust 桌面引擎（macOS ~9.6 MB .dmg / Windows 自包含 WinUI 3 + DX12，零 Electron），内置 22 工具 MCP AI 协绘（saier-studio mcp-stdio）、wgpu GPU 瓦片计算、SQLite .saier 60 秒自动保存、纯净延时 MP4/MOV 导出与 Blender 5.2 实时桥接。',
      heroTitle: '下载云绘桌面客户端',
      openWebPreview: '打开 Web 预览版',
      releaseNotesLink: '查看 GitHub Release 说明',
      sha256Label: 'SHA-256',
      title: '客户端下载 · 云绘',
    },
    notices: {
      close: '关闭',
      projectDraftClearFailed: '无法丢弃本地草稿。',
      projectDraftReadFailed: '无法读取本地草稿。',
      projectDraftRestoreFailed: '无法恢复本地草稿。',
      projectDraftSaveFailed: '无法保存本地草稿。',
      brushPresetMissingEngine: '这个预设依赖的外部笔刷引擎尚未加载。',
      brushPresetRequiresSampler: '这个笔刷需要画布取色采样；请使用 tile 后端后再选择涂抹 / 水彩类笔刷。',
      brushPresetUnavailable: '笔刷不可用',
      brushImportFailed: '无法导入这个笔刷。',
      brushImportInvalidAbr: '无法从这个 .abr 文件解析灰度笔尖样本。',
      brushImportInvalidMyPaint: '这个 .myb 文件不像有效的 MyPaint 笔刷预设。',
      brushImportInvalidPngCard: '这张 PNG 图片里没有嵌入云绘笔刷数据包。',
      brushImportInvalidSaierBrush: '这个 .saierbrush 笔刷包无效或已损坏。',
      brushImportSavedLocally: '笔刷已导入本地，但云同步失败。',
      brushImportSucceeded: '笔刷已导入',
      brushImportUnsupported: '请导入 .saierbrush、.myb、.abr 或云绘分享卡 PNG。',
      brushImportUnsupportedSai: 'SAI 笔刷预设暂无开放格式；请导入 .saierbrush、.myb 或 .abr。',
      brushShareLinkCopied: '已复制在线试画分享链接。',
      brushPublishedToMarketplace: '笔刷已发布到开源广场',
      brushMarketplacePrCopied: '已复制目录 PR JSON，可提交到开源仓库。',
      projectImportFailed: '无法打开这个工程。',
      projectImportInvalidJson: '所选文件不是有效 JSON。',
      projectImportInvalidProject: '这个 JSON 不是有效的云绘工程。',
      projectImportReadFailed: '无法读取所选文件。',
    },
    account: {
      checking: '同步中',
      error: '账户异常',
      nativeApp: '云乐坊 App',
      openSettings: '打开云乐坊账户设置',
      signIn: '登录',
      signedIn: '已登录',
      signingIn: '登录中',
    },
    activities: {
      close: '关闭活动',
      loadFailed: 'Activity 插件加载失败，请稍后重试。',
      loading: '正在加载 Activity…',
      unavailable: '这个 Activity 插件不可用。',
    },
    cloudFiles: {
      brushLibrary: '笔刷库',
      brushLibraryCount: '笔刷数',
      brushLibraryEmpty: '暂无已同步的自定义笔刷',
      brushLibrarySync: '同步笔刷',
      brushLibrarySynced: '上次同步',
      disconnectFiles: '断开文件账号',
      brushLibrarySyncing: '正在同步笔刷...',
      checkingQuota: '正在检查云空间...',
      close: '关闭',
      confirmRemove: '删除这个云端文件？',
      deleting: '删除中...',
      downloadFailed: '云端文件下载失败。',
      downloading: '读取中...',
      empty: '暂无云端文件',
      finalizing: '正在确认上传...',
      invalidLibrary: '这个云端文件不是有效的云绘笔刷库。',
      invalidProject: '这个云端文件不是有效的云绘工程。',
      load: '载入',
      loading: '正在加载文件...',
      maxFileSize: '文件上限',
      memberPlan: '会员云空间',
      name: '名称',
      missingDatabase: '云端文件索引不可用，请检查云存储服务状态。',
      missingStorage: '云存储不可用，请检查 storage.yunle.fun 连接与授权状态。',
      normalPlan: '普通云空间',
      notAuthenticated: '登录云乐坊后可同步文件。',
      quotaAvailable: '可用',
      quotaExceeded: '云乐坊云空间不足，无法上传这个文件。',
      quotaUsed: '已用',
      recentFiles: '最近文件',
      refresh: '刷新',
      renaming: '重命名中...',
      rename: '重命名',
      renameFailed: '云端文件重命名失败。',
      remove: '删除',
      reservationExpired: '上传预留已过期，请重试。',
      saveRename: '保存名称',
      signIn: '登录',
      signInRequired: '登录云乐坊后可使用共享云空间。',
      size: '大小',
      title: '云同步',
      tooLarge: '工程文件超过单文件大小上限。',
      updated: '更新时间',
      uploadCurrent: '上传当前文件',
      uploading: '上传中...',
    },
    cloudRooms: {
      backendGated: '需要配置云端房间 HTTP 服务（NUXT_PUBLIC_SAIER_ROOMS_API）。前端入口已接好，真实共享依赖后端上线。',
      backendUnavailable: '云端房间服务尚未配置或暂不可用。',
      close: '关闭',
      copyFailed: '房间链接复制失败。',
      copyLink: '复制链接',
      copySucceeded: '房间链接已复制',
      create: '创建房间',
      createTitle: '从当前画布创建',
      creating: '正在创建房间...',
      driverEditor: '主控编辑者',
      errorTitle: '云端房间错误',
      forbidden: '你没有权限访问这个房间。',
      invalidSnapshot: '房间快照不是有效的云绘工程。',
      join: '加入房间',
      joinInput: '房间链接或 ID',
      joinTitle: '加入共享房间',
      joining: '正在加入房间...',
      leave: '离开房间',
      members: '成员',
      modeDriver: '主控',
      modeMultiEditor: '多人编辑',
      modeViewer: '观看',
      noEditorAvailable: '先把成员设为编辑者后才能使用主控模式。',
      notAuthenticated: '登录云乐坊后可使用云端房间。',
      owner: '房主',
      ownerTools: '房主管理',
      readOnly: '只读',
      readOnlyBlocked: '当前共享房间为只读，请下载或另存副本后再编辑。',
      readOnlyTitle: '房间为只读',
      revisionConflict: '房间已被远端更新，同步完成后请重试该操作。',
      roleEditor: '编辑者',
      roleOwner: '房主',
      roleViewer: '观看者',
      roomNotFound: '房间不存在或邀请链接已失效。',
      roomMode: '房间模式',
      saveRoomMode: '保存模式',
      setRoleEditor: '设为编辑者',
      setRoleViewer: '设为观看者',
      share: '分享',
      shareFailed: '房间链接分享失败。',
      shareLink: '分享链接',
      shareTitle: 'Saier 共享画布',
      signIn: '登录',
      status: '房间已连接',
      title: '云端房间',
      tooLarge: '工程文件超过房间快照上限。',
    },
    menu: {
      file: '文件',
      activities: '活动',
      newCanvas: '新建画布',
      openProject: '打开工程',
      saveProject: '保存工程',
      cloudSync: '云同步...',
      cloudRoom: '云端房间...',
      brushStudio: '笔刷工作室...',
      brushMarketplace: '开源笔刷市场...',
      importBrush: '导入笔刷...',
      openImage: '打开图片…',
      importImage: '置入图片为图层…',
      exportPreview: '预览导出',
      download: '导出图片…',
      replayViewer: '轨迹复现预览…',
      edit: '编辑',
      undo: '撤销',
      redo: '重做',
      view: '视图',
      zoomIn: '放大',
      zoomOut: '缩小',
      language: '语言',
      appearance: '外观',
      themeSystem: '跟随系统',
      themeLight: '亮色',
      themeDark: '暗色',
      help: '帮助',
      downloadClient: '下载原生客户端...',
      helpManual: '帮助手册',
      issueFeedback: '问题反馈（支持中心）',
      exportDiagnostics: '导出诊断日志',
      aboutSaier: '关于 Saier...',
      keyboardShortcuts: '快捷键设置...',
      filter: '滤镜',
      repeatFilter: '上次滤镜',
      adjustments: '调整',
      invert: '反相',
      grayscale: '灰度',
      blur: '模糊',
      gaussianBlur: '高斯模糊...',
      pixelate: '像素化...',
      window: '窗口',
      showPanels: '显示操作面板',
      showColorPanels: '显示颜色面板',
      collapsePanel: '折叠面板',
      detachPanel: '分离面板',
      expandPanel: '展开面板',
      hidePanel: '隐藏面板',
      brushOptionsPanel: '画笔参数',
      operationPanel: '操作面板',
      layerPanel: '图层面板',
      navigatorPanel: '导航器',
      diagnosticsPanel: '诊断面板',
      colorWheelPanel: '色轮',
      colorPalettePanel: '色板',
      rgbSlidersPanel: 'RGB 滑块',
      tools: '工具',
      brush: '画笔',
      eraser: '橡皮擦',
      pan: '平移',
      image: '图片',
      selection: '选择',
      recordingStart: '开始笔迹录制',
      recordingStop: '停止笔迹录制',
      recordingReplay: '回放上一笔',
      recordingClear: '清空录制笔迹',
      layers: '图层',
      addLayer: '新建图层',
      addGroup: '新建图层组',
      showActiveLayer: '显示当前图层',
      moveActiveLayerUp: '当前图层上移',
      moveActiveLayerDown: '当前图层下移',
      removeActiveLayer: '删除当前图层',
    },
    navigator: {
      empty: '暂无预览',
      panCanvas: '平移画布',
      refresh: '刷新预览',
      resetView: '重置视图',
      title: '导航器',
    },
    recording: {
      applyToCanvas: '重绘到画布',
      appliedToCanvas: '已将轨迹重绘到画布',
      closePreview: '关闭回放预览',
      emptyHint: '先开启录制，再绘制笔迹即可回放',
      exportFailed: '无法导出轨迹 JSON。',
      exportLog: '导出轨迹 JSON',
      importFailed: '无法导入这个轨迹 JSON。',
      importLog: '导入轨迹 JSON',
      imported: '轨迹已导入',
      invalidLog: '所选文件不是有效的云绘轨迹 JSON（saier.trajectory.v1）。',
      skippedOpsSuffix: '条原生专用操作已跳过',
      pause: '暂停回放',
      play: '播放回放',
      position: '回放位置',
      previewActive: '回放预览中 · 原画布不会被修改',
      reset: '重置回放位置',
      speed: '回放速度',
      step: '步进回放',
    },
    shortcuts: {
      title: '快捷键设置',
      search: '搜索',
      searchPlaceholder: '搜索命令',
      resetDefaults: '恢复默认',
      close: '关闭',
      category: '分类',
      command: '命令',
      shortcut: '快捷键',
      noResults: '没有匹配的快捷键',
      unassigned: '未分配',
      categories: {
        app: '应用',
        brush: '画笔',
        edit: '编辑',
        file: '文件',
        filter: '滤镜',
        layers: '图层',
        recording: '笔迹录制',
        selection: '选择',
        tools: '工具',
        view: '视图',
      },
      commands: {
        'app:keyboard-shortcuts': '快捷键设置',
        'brush:size-down': '减小画笔大小',
        'brush:size-up': '增大画笔大小',
        'brush:open-studio': '打开笔刷工作室',
        'brush:open-marketplace': '打开开源笔刷市场',
        'edit:redo': '重做',
        'edit:undo': '撤销',
        'file:download': '导出图片…',
        'file:cloud-room': '云端房间',
        'file:cloud-sync': '云同步',
        'file:export-preview': '预览导出',
        'file:import-brush': '导入笔刷',
        'file:open-image': '打开图片',
        'file:import-image': '置入图片为图层',
        'file:new': '新建画布',
        'file:open-project': '打开工程',
        'file:save-project': '保存工程',
        'filter:grayscale': '灰度',
        'filter:invert': '反相',
        'filter:repeat': '上次滤镜',
        'layer:add': '新建图层',
        'layer:add-group': '新建图层组',
        'layer:move-down': '当前图层下移',
        'layer:move-up': '当前图层上移',
        'layer:remove': '删除当前图层',
        'recording:toggle': '切换笔迹录制',
        'recording:replay-last': '回放上一笔',
        'recording:clear': '清空录制笔迹',
        'recording:export-log': '导出轨迹 JSON',
        'recording:import-log': '导入轨迹 JSON',
        'recording:apply-to-canvas': '将轨迹重绘到画布',
        'recording:pause': '暂停回放',
        'recording:play': '播放回放',
        'recording:close-preview': '关闭回放预览',
        'recording:seek-start': '重置回放位置',
        'recording:step-forward': '步进回放',
        'selection:cancel': '取消选择',
        'tool:brush': '画笔',
        'tool:drag': '平移',
        'tool:eraser': '橡皮擦',
        'tool:image': '图片',
        'tool:selection': '选择',
        'view:reset': '重置视图',
        'view:zoom-in': '放大',
        'view:zoom-out': '缩小',
      },
    },
    status: {
      ready: '就绪',
      tool: '工具',
      layer: '图层',
      noLayer: '无图层',
    },
    controls: {
      backgroundColor: '背景色',
      blue: '蓝',
      brush: '画笔',
      colorPicker: '颜色选择器',
      eraser: '橡皮擦',
      foregroundColor: '画笔颜色',
      green: '绿',
      hex: 'Hex',
      hue: '色相',
      image: '导入图片',
      palette: '色板',
      red: '红',
      selection: '选择',
      saturation: '饱和度',
      styleClassic: '分离',
      styleDisc: '圆盘',
      styleSquare: '方块',
      value: '明度',
      wheelStyle: '色轮样式',
      clear: '清空',
      zoomIn: '放大',
      zoomOut: '缩小',
      extract: '预览导出',
      download: '下载',
      undo: '撤销',
      redo: '重做',
    },
    brushOptions: {
      advanced: '画笔动态',
      mixing: '颜色混合',
      pressure: '压感',
      stabilizer: '抖动修正',
      size: '大小',
      opacity: '不透明度',
      spacing: '间距',
      hardness: '硬度',
      flow: '流量',
      smudge: '取色',
      colorAmount: '自色',
      dilution: '稀释',
      persistence: '留色',
      wetEdge: '湿边',
      density: '浓度',
      paperTexture: '纸纹',
      paperTextureStrength: '颗粒',
      missingEngine: '外部笔刷引擎尚未加载',
      requiresTileBackend: '需要 tile 后端',
      unavailablePreset: '当前无法使用此笔刷',
      addBrush: '保存当前画笔',
      addGroup: '新建画笔分组',
      brushGroups: '画笔分组',
      brushPresets: '画笔预设',
      customBrush: '自定义',
      customGroupName: '自定义分组',
      groupLabels: {
        Sketching: '草稿',
        Inking: '勾线',
        Painting: '绘画',
        Blending: '混色',
        Texture: '肌理',
      },
      removeBrush: '删除自定义画笔',
      removeGroup: '删除画笔分组',
      studioTitle: '笔刷工作室',
      marketplaceTitle: '笔刷市场',
      presetLabels: {
        'pen': '钢笔',
        'pencil': '铅笔',
        'marker': '马克笔',
        'airbrush': '喷枪',
        'calligraphy': '书法',
        'smudge': '涂抹',
        'blender': '混色',
        'watercolor': '水彩',
        'flat-oil': '平头油画',
        'charcoal': '炭笔',
        'foliage-scatter': '枝叶散布',
      },
    },
    memory: {
      browser: '浏览器',
      diagnostics: '诊断',
      estimated: '估算',
      event: '事件',
      input: '输入',
      inputDevice: '设备',
      inputDrawing: '绘制中',
      inputNo: '否',
      inputPressure: '压感',
      inputSamples: '采样 / 合并',
      inputTilt: '倾斜 / 旋转',
      inputYes: '是',
      status: '内存',
      surface: '画布资源',
      total: '估算',
      undo: '撤销',
      unavailable: '不可用',
      risk: {
        normal: '正常',
        watch: '关注',
        high: '高',
      },
    },
    documents: {
      tabs: '文件',
      newCanvas: '新建画布',
      closeDocument: '关闭文件',
      title: '新建画布',
      name: '名称',
      width: '宽度',
      height: '高度',
      preset: '预设',
      custom: '自定义',
      preview: '画布预览',
      aspectRatio: '比例',
      create: '创建',
      cancel: '取消',
      size: '尺寸',
      invalidSize: '请输入 64 到 8192 的整数像素。',
      unsavedChangesTitle: '未保存的更改',
      unsavedChangesConfirm: '当前文件有未保存的更改，确定要丢弃吗？',
      discardChanges: '丢弃更改',
      defaultName: '画布',
      draftRecovery: {
        close: '丢弃草稿',
        discard: '丢弃草稿',
        file: '文件',
        message: '检测到上次会话留下的浏览器草稿。',
        restore: '恢复草稿',
        size: '画布',
        title: '恢复未保存内容',
        updatedAt: '保存时间',
        unknownName: '未命名草稿',
      },
      presets: {
        square512: '方形 512',
        square1024: '方形 1024',
        hd: '横屏 16:9',
        portrait: '竖屏 9:16',
        a4: 'A4 300dpi',
        large4096: '大画布 4096',
      },
    },
    layers: {
      title: '图层',
      addLayer: '新建图层',
      addGroup: '新建图层组',
      hideLayer: '隐藏图层',
      showLayer: '显示图层',
      moveUp: '上移',
      moveDown: '下移',
      moveIn: '移入下方图层组',
      moveOut: '移出图层组',
      removeLayer: '删除图层',
      ungroup: '解散图层组',
      collapseGroup: '折叠图层组',
      expandGroup: '展开图层组',
      addMask: '添加图层蒙版',
      removeMask: '删除图层蒙版',
      enableMask: '启用图层蒙版',
      disableMask: '停用图层蒙版',
      paintContent: '绘制图层内容',
      paintMask: '绘制图层蒙版',
      defaultLayerName: '图层',
      defaultGroupName: '图层组',
      blendModes: {
        normal: '正常',
        multiply: '正片叠底',
        screen: '滤色',
        overlay: '叠加',
        darken: '变暗',
        lighten: '变亮',
        add: '添加',
      },
    },
    brushStudio: {
      title: '笔刷工作室',
      close: '关闭',
      tabShape: '笔尖与形状',
      tabDynamics: '动态与抖动',
      tabGrain: '纸纹与混色',
      tabShare: '信息与分享',
      tipShape: '笔尖形状',
      uploadTipImage: '上传笔尖图',
      invertTip: '反相上传的灰度图',
      roundness: '圆度',
      rotation: '固定旋转',
      angleFollow: '跟随行笔方向旋转',
      hardness: '边缘硬度',
      size: '默认笔径',
      opacity: '不透明度',
      spacing: '笔触间距',
      scatter: '垂直散布',
      scatterAlong: '切向散布',
      sizeJitter: '大小抖动',
      opacityJitter: '透明抖动',
      angleJitter: '角度抖动',
      hueJitter: '色相抖动',
      taperIn: '起笔出锋',
      taperOut: '收笔出锋',
      flow: '喷枪流量',
      pressureCurve: '压感曲线',
      engine: '渲染引擎',
      paperTexture: '纸纹材质',
      paperNone: '无纸纹',
      paperStrength: '纸纹深度',
      paperScale: '纸纹缩放',
      uploadPaperImage: '上传纸纹图',
      smudge: '画布取色',
      colorAmount: '自色混合',
      dilution: '水分稀释',
      persistence: '色料留存',
      wetEdge: '水痕湿边',
      density: '落墨浓度',
      name: '笔刷名称',
      group: '所属分组',
      description: '笔刷说明',
      tags: '标签（逗号分隔）',
      authorName: '作者署名',
      authorHandle: '主页 / 账号',
      authorSupportUrl: '打赏 / 商店外链（爱发电 / Ko-fi / Gumroad / BOOTH）',
      license: '开源协议',
      remixedFrom: '二改源自',
      exportPackage: '导出 .saierbrush',
      exportShareCard: '生成分享卡 PNG',
      copyTryLink: '复制试画链接',
      publishMarketplace: '发布到笔刷广场',
      padTitle: '实时交互试画板',
      padHint: '用数位笔或鼠标在此直接涂画，实时测试压感、散布与混色手感',
      padClear: '清屏',
      padLight: '浅底',
      padDark: '深底',
      reset: '重置',
      saveNew: '另存为新笔刷',
      apply: '应用更改',
    },
    brushMarketplace: {
      title: '开源笔刷市场',
      close: '关闭',
      tabExplore: '发现笔刷',
      tabUpload: '上传与分享',
      tabOrders: '订单与收益',
      searchPlaceholder: '搜索笔刷名、作者或标签…',
      sortPopular: '最热门',
      sortNewest: '最新',
      sortName: '名称',
      allCategories: '全部',
      categoryLineart: '勾线',
      categorySketch: '草稿 / 素描',
      categoryPainting: '厚涂 / 绘画',
      categoryWatercolor: '水彩 / 湿画',
      categoryTexture: '网点 / 肌理',
      categoryFx: '散布 / 特效',
      categoryCommunity: '社区分享',
      allLicenses: '全部协议',
      allEditions: '全部版本',
      editionFree: '纯开源免费',
      editionSample: '免费试画版',
      editionPaid: '站内付费（云点）',
      sampleBadge: '试画版',
      paidBadge: '云点',
      ownedBadge: '已购',
      unlockFullPack: '解锁',
      installOwnedPack: '安装完整版',
      insufficientCoinsHint: '云点余额不足',
      topUpDeficitBtn: '补差充值',
      scopePurchased: '已购笔刷',
      fullPackBtn: '完整包',
      tryLive: '在线试画',
      install: '一键安装',
      installed: '已安装',
      remix: '二改 Remix',
      downloads: '次安装',
      likes: '赞',
      liveTrialTitle: '在线试画沙盒',
      liveTrialClear: '清屏',
      selectPresetLabel: '选择要分享的自定义笔刷',
      importFileLabel: '或导入 .saierbrush / .myb / .abr / 分享卡 PNG',
      categoryLabel: '分类',
      descriptionLabel: '笔刷简介',
      authorLabel: '作者署名',
      licenseLabel: '开源协议',
      distributionLabel: '发布类型',
      distributionFreeOption: '纯免费开源',
      distributionSampleOption: '免费试画版 + 完整包外链',
      fullPackUrlLabel: '完整包外部商店地址（https://）',
      fullPackUrlPlaceholder: 'https://booth.pm/... / 爱发电 / Gumroad',
      fullPackLabelLabel: '完整包简短说明（可选）',
      fullPackLabelPlaceholder: '例如：完整 18 支油画笔套组',
      supportLinksLabel: '作者打赏 / 商店链接（可选，每行一条，最多 4 条）',
      supportLinksHint: '自动识别爱发电、Ko-fi、Gumroad、BOOTH、Patreon、GitHub Sponsors 或个人 HTTPS 站点。',
      invalidUrlHint: '仅支持有效的 https:// 链接（禁止 http 或带账号密码的链接）。',
      publishBtn: '发布到开源广场',
      downloadPackBtn: '下载 .saierbrush 包',
      shareCardBtn: '下载分享卡 PNG',
      copyLinkBtn: '复制在线试画链接',
      copyPrJsonBtn: '复制目录 PR JSON',
      emptyState: '没有找到匹配的笔刷。',
    },
  },
}

const locale = shallowRef<SiteLocale>('zh')
let isInitialized = false

export function useSiteI18n() {
  if (import.meta.client && !isInitialized) {
    isInitialized = true
    const stored = window.localStorage.getItem(STORAGE_KEY)
    if (isSiteLocale(stored))
      locale.value = stored
    else if (!navigator.language.toLowerCase().startsWith('zh'))
      locale.value = 'en'
  }

  const text = computed(() => messages[locale.value])
  const currentLocaleOption = computed(() => localeOptionFor(locale.value))
  const htmlLang = computed(() => currentLocaleOption.value.htmlLang)

  function setLocale(value: SiteLocale): void {
    locale.value = value
    if (import.meta.client)
      window.localStorage.setItem(STORAGE_KEY, value)
  }

  return {
    currentLocaleOption,
    htmlLang,
    locale,
    localeOptions: SITE_LOCALE_OPTIONS,
    setLocale,
    text,
  }
}

function isSiteLocale(value: string | null): value is SiteLocale {
  return SITE_LOCALE_OPTIONS.some(option => option.code === value)
}

function localeOptionFor(value: SiteLocale): SiteLocaleOption {
  return SITE_LOCALE_OPTIONS.find(option => option.code === value) ?? SITE_LOCALE_OPTIONS[0]
}
