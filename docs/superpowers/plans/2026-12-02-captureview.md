# CaptureView Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Un viewer macOS natif en Rust pour carte d'acquisition HDMI UVC (UGREEN 25854/CM716) : preview vidéo 1080p60 en rendu GPU direct (zéro copie CPU), audio USB avec volume réglable, UI native AppKit (menus + barre de contrôle), sélection de source et de format.

**Architecture:** AppKit pur Rust via les crates `objc2-*`. La vidéo passe par `AVCaptureSession` + `AVCaptureVideoPreviewLayer` (backing layer d'une `NSView` custom) — les frames restent en mémoire GPU. L'audio passe par une **session AVCapture/CoreAudio séparée** (évite que la synchro A/V fasse dropper des frames vidéo) routée vers la sortie par défaut. Menus natifs (Source / Format / Audio / Rafraîchir) + barre de contrôle en bas de fenêtre (pop-ups, slider de volume, statut + fps). Préférences persistées via `NSUserDefaults`.

**Tech Stack:** Rust stable, macOS 12+, crates `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-av-foundation`, `objc2-quartz-core`, `objc2-core-audio` (fallback audio), `objc2-core-foundation`, `objc2-core-media`, `dispatch2`, `block2`. Build release + bundle `.app` via `build.rs` + `scripts/build-app.sh`. Xcode Command Line Tools requis.

**Spec:** Conversation du 2026-12-02 — approche 1 (preview layer natif) + UI friendly AppKit native, validée par l'utilisateur.

## Global Constraints

- macOS 12+ uniquement, Apple Silicon + Intel (universal si possible)
- Aucune dépendance lourde : pas de webview, pas de wgpu/egui/iced, pas de FFmpeg/GStreamer
- Binaire release visé < 5 Mo ; preview à ~1–4 % CPU
- Permissions `NSCameraUsageDescription` + `NSMicrophoneUsageDescription` dans `Info.plist` (sinon macOS tue le process)
- Pas d'enregistrement, pas de streaming, pas d'overlays — viewer uniquement (YAGNI)
- La carte sort du **MJPEG sur USB 2.0** : ne jamais demander de format uncompressé à 1080p60, laisser AVFoundation négocier ; le menu Format liste uniquement les formats réellement annoncés par le device
- Nom de l'app : **CaptureView**

## Review Focus

1. **Carte branchée sur un hub USB 2.0 ou adaptateur** → le flux peut tomber à 30 fps ou 480p : le menu Format doit refléter le format *actuellement négocié*, pas seulement les formats annoncés.
2. **Audio dans la même session que la vidéo** → chute de fps connue sur macOS : l'audio DOIT être une session séparée (test : fps stable quand le slider bouge).
3. **Hot-plug (carte débranchée/rebranchée)** → pas de crash, rescan auto, retour à l'état « No signal » proprement.
4. **HDCP / pas de signal HDMI** → preview noire, l'UI doit afficher « No signal » après ~1 s sans frames (pas de spinner infini).
5. **Première ouverture sans permission caméra/micro** → demande propre, message d'aide dans l'UI si refusé (pas de crash silencieux).

---

## File Structure

```
rustcapture/
├── Cargo.toml                  # deps objc2-*, crate-type bin, macOS target
├── build.rs                    # link frameworks AppKit/AVFoundation/AVKit/QuartzCore/CoreAudio
├── Info.plist                  # NSCameraUsageDescription, NSMicrophoneUsageDescription, bundle id
├── scripts/
│   └── build-app.sh            # cargo build --release + assemble CaptureView.app
├── src/
│   ├── main.rs                 # point d'entrée, NSApplication + run loop
│   ├── app_delegate.rs         # NSApplicationDelegate : menus, actions, préférences
│   ├── model.rs                # types partagés : VideoDeviceInfo, VideoFormatInfo, AppState
│   ├── capture.rs              # énumération devices/formats, AVCaptureSession, preview layer, hot-plug
│   ├── audio.rs                # session audio séparée, énumération inputs, volume, mute
│   ├── preview_view.rs         # NSView subclass dont le backing layer est AVCaptureVideoPreviewLayer
│   ├── controls.rs             # barre de contrôle : NSPopUpButton source/format, NSSlider volume, label statut/fps
│   └── prefs.rs                # NSUserDefaults : dernière source, dernier format, volume
└── tests/ (ou #[cfg(test)] dans chaque module)
    └── model.rs tests          # parsing des formats, sélection "best format", persistance
```

---

### Task 1: Scaffolding projet + build macOS

**Files:**
- Create: `rustcapture/Cargo.toml`
- Create: `rustcapture/build.rs`
- Create: `rustcapture/Info.plist`
- Create: `rustcapture/scripts/build-app.sh`
- Create: `rustcapture/src/main.rs` (stub : NSApplication qui tourne avec une fenêtre vide 960×600)

**Interfaces:**
- Produces: un binaire `cargo build --release` qui se lance et ouvre une fenêtre vide nommée « CaptureView ».

- [ ] **Step 1:** Écrire `Cargo.toml` avec les deps `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-av-foundation`, `objc2-quartz-core`, `objc2-core-audio`, `objc2-core-foundation`, `objc2-core-media`, `dispatch2`, `block2` (versions compatibles, features par défaut), `[[bin]] name = "captureview"`.
- [ ] **Step 2:** Écrire `build.rs` qui émet `cargo:rustc-link-lib=framework=AppKit` etc. pour AppKit, AVFoundation, QuartzCore, CoreAudio, CoreFoundation, CoreMedia, CoreVideo.
- [ ] **Step 3:** Écrire `Info.plist` avec `CFBundleName=CaptureView`, `NSCameraUsageDescription`, `NSMicrophoneUsageDescription`, `LSUIElement=false`.
- [ ] **Step 4:** Écrire `scripts/build-app.sh` : `cargo build --release`, puis copie le binaire dans `dist/CaptureView.app/Contents/MacOS/`, copie `Info.plist` dans `Contents/`, crée `Contents/PkgInfo` (`APPL????`), `chmod +x`.
- [ ] **Step 5:** `main.rs` minimal : `NSApplication::sharedApplication()`, `setActivationPolicyRegular`, création d'une `NSWindow` 960×600 « CaptureView », `makeKeyAndOrderFront`, `app.run()`.
- [ ] **Step 6: Vérification :** `./scripts/build-app.sh && open dist/CaptureView.app` → fenêtre vide s'ouvre.
- [ ] **Step 7: Commit** « scaffold: macOS app bundle with empty window ».

### Task 2: Modèle de données (testable sans hardware)

**Files:**
- Create: `rustcapture/src/model.rs`

**Interfaces:**
- Consumes: rien
- Produces: `VideoDeviceInfo { unique_id: String, name: String }`, `VideoFormatInfo { width: i32, height: i32, fps: f64, description: String }`, `fn best_format(formats: &[VideoFormatInfo]) -> Option<VideoFormatInfo>` (préfère 1920×1080 puis le fps le plus élevé), `fn format_label(f: &VideoFormatInfo) -> String` → `"1920×1080 @ 60 fps"`, `AppState { selected_device: Option<String>, selected_format: Option<(i32,i32,f64)>, volume: f32, muted: bool }`.

- [ ] **Step 1: Test unitaire (écrit d'abord, échoue)** dans `src/model.rs` `#[cfg(test)]` : `best_format` retourne 1080p60 quand présent parmi [720p60, 1080p30, 1080p60] ; retourne 1080p30 si pas de 60 ; retourne None liste vide ; `format_label` formate `"1920×1080 @ 59.94 fps"` avec arrondi propre.
- [ ] **Step 2:** `cargo test` → FAIL (fonctions inexistantes).
- [ ] **Step 3:** Implémenter `model.rs` (types + `best_format` + `format_label`).
- [ ] **Step 4:** `cargo test` → PASS.
- [ ] **Step 5: Commit** « model: device/format types + best_format selection ».

### Task 3: Preview view + énumération des devices vidéo + session capture

**Files:**
- Create: `rustcapture/src/capture.rs`
- Create: `rustcapture/src/preview_view.rs`
- Modify: `rustcapture/src/main.rs`

**Interfaces:**
- Consumes: `model.rs` (`VideoDeviceInfo`, `VideoFormatInfo`)
- Produces: `fn list_video_devices() -> Vec<VideoDeviceInfo>`, `fn list_formats(device: &AVCaptureDevice) -> Vec<(VideoFormatInfo, Retained<AVCaptureDeviceFormat>)>`, `struct CaptureEngine` avec `fn open(device_id: &str) -> Result<Self, String>`, `fn set_format(&mut self, fmt_index: usize) -> Result<(), String>`, `fn preview_layer(&self)`, `fn frames(&self) -> u64` (compteur atomique via `AVCaptureVideoDataOutput`).

- [ ] **Step 1:** `preview_view.rs` : `define_class!` NSView subclass `PreviewView` avec ivar `Option<Retained<AVCaptureVideoPreviewLayer>>`, méthode `set_preview_layer(layer)` qui fait `setLayer(layer)` + `setWantsLayer(true)`.
- [ ] **Step 2:** `capture.rs` : `list_video_devices()` via `AVCaptureDevice::devices_with_media_type(AVMediaTypeVideo)`, filtre les devices externes/UVC (nom contenant "USB" ou deviceType External) en priorité, garde tout en fallback.
- [ ] **Step 3:** `list_formats()` : lit `device.formats()`, `format_description()` → dimensions, filtre les formats vidéo valides (largeur ≥ 1280), lit `video_supported_frame_rate_ranges()`, déduplique par (w,h,fps max), garde le `Retained<AVCaptureDeviceFormat>` associé.
- [ ] **Step 4:** `CaptureEngine::open` : crée `AVCaptureSession`, `AVCaptureDeviceInput`, `AVCaptureVideoDataOutput` (compteur de frames, `alwaysDiscardsLateVideoFrames=true`), `AVCaptureVideoPreviewLayer::layerWithSession`, `setVideoGravity(resizeAspect)`, `session.startRunning()`.
- [ ] **Step 5:** `set_format()` via `lockForConfiguration` + `activeFormat` + `activeVideoMinFrameDuration(CMTime 1/fps)`.
- [ ] **Step 6: Vérification :** `cargo build` passe ; test manuel si carte branchée : `println!` des devices/formats.
- [ ] **Step 7: Commit** « capture: AVFoundation session + preview layer + device/format enumeration ».

### Task 4: Audio (session séparée + volume)

**Files:**
- Create: `rustcapture/src/audio.rs`

**Interfaces:**
- Consumes: `AppState` (volume, muted)
- Produces: `fn list_audio_inputs() -> Vec<AudioDeviceInfo { id, name }>`, `struct AudioEngine` avec `fn open(device_id: &str) -> Result<Self, String>`, `fn set_volume(f32)`, `fn set_muted(bool)`, `fn close()`. Contrainte : session **indépendante** de la session vidéo (AVCaptureSession audio-only + `AVCaptureAudioPreviewOutput` si dispo dans `objc2-av-foundation`, sinon fallback CoreAudio HAL).

- [ ] **Step 1:** Énumération des devices audio input via `AVCaptureDevice::devices_with_media_type(AVMediaTypeAudio)` (couvre les inputs UVC), tri : externe/USB d'abord.
- [ ] **Step 2:** `AudioEngine` : `AVCaptureSession` séparée + `AVCaptureDeviceInput` audio + `AVCaptureAudioPreviewOutput` avec `setVolume` ; `startRunning`.
- [ ] **Step 3:** `set_volume` / `set_muted` (mute = volume 0 en gardant la valeur précédente).
- [ ] **Step 4: Vérification :** `cargo build` passe ; test manuel avec carte : son audible, volume réglable.
- [ ] **Step 5: Commit** « audio: separate capture session with preview output + volume ».

### Task 5: UI — menus + barre de contrôle

**Files:**
- Create: `rustcapture/src/controls.rs`
- Create: `rustcapture/src/app_delegate.rs`
- Modify: `rustcapture/src/main.rs`

**Interfaces:**
- Consumes: `capture.rs`, `audio.rs`, `model.rs`
- Produces: menu Application/Fichier : **Source ▸**, **Format ▸**, **Audio ▸**, **Rafraîchir**, **Quitter** ; barre de contrôle : `NSPopUpButton` Source, `NSPopUpButton` Format, `NSSlider` volume + bouton mute, `NSTextField` statut (« 1920×1080 @ 60 fps » / « No signal »). Hot-plug rescan via `AVCaptureDeviceWasConnected/Disconnected`.

- [ ] **Step 1:** `app_delegate.rs` : `NSApplicationDelegate` + `applicationDidFinishLaunching` (construit fenêtre, contrôle, menus, timer statut).
- [ ] **Step 2:** `controls.rs` : construction `NSStackView` horizontal en bas, pop-ups + slider + label.
- [ ] **Step 3:** Actions : `sourceChanged:`, `formatChanged:`, `audioChanged:`, `volumeChanged:`, `toggleMute:`, `refreshSources:` ; wiring vers les engines, main thread.
- [ ] **Step 4:** Timer 0.5 s : lit le compteur de frames ; si delta 0 pendant > 1 s → « No signal », sinon « 1920×1080 @ 60 fps » + fps mesuré.
- [ ] **Step 5: Vérification :** `cargo build` + lancement app ; test manuel carte (image, son, changement source/format, hot-plug).
- [ ] **Step 6: Commit** « ui: native menus + control bar + hot-plug rescan + status ».

### Task 6: Préférences + polish

**Files:**
- Create: `rustcapture/src/prefs.rs`
- Modify: `app_delegate.rs`, `controls.rs`, `scripts/build-app.sh`, `README.md`

**Interfaces:**
- Produces: `prefs::load() -> AppState`, `prefs::save(&AppState)` via `NSUserDefaults` (clés `selectedDeviceID`, `formatWidth/Height/fps`, `volume`, `muted`, `audioDeviceID`). Au lancement : restaure source/format/volume ; fallback premier device si absent.

- [ ] **Step 1:** Implémenter `prefs.rs` avec un trait `PrefsStore` + `MemoryStore` (tests) + `UserDefaultsStore` (app) ; tests round-trip.
- [ ] **Step 2:** Câbler dans `app_delegate` (restore au lancement, save à chaque changement).
- [ ] **Step 3:** Polish : titre fenêtre = statut, `Cmd+R` rafraîchir, `Cmd+Q` quitter, `README.md` (build + usage), taille binaire vérifiée.
- [ ] **Step 4: Vérification finale :** build release < 5 Mo, app complète, hot-plug, prefs persistées.
- [ ] **Step 5: Commit** « prefs + polish + README ».

---

## Ordre et dépendances

Task 1 → Task 2 (indépendant, faisable en parallèle de 1) → Task 3 → Task 4 → Task 5 → Task 6. Chaque tâche se termine par un état vérifiable. Tests unitaires : `model.rs` et `prefs.rs` ; le reste est vérifié manuellement avec la carte branchée.

## Recommandation d'exécution

**Native (inline)** — tâches très séquentielles, chaque tâche consomme l'interface exacte de la précédente ; un subagent frais par tâche n'apporterait pas grand-chose, et une erreur de bindings objc2 coûte cher à rattraper en aveugle.
