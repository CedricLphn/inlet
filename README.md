# CaptureView

Un viewer macOS minimaliste pour cartes d'acquisition HDMI UVC — pensé pour la
**UGREEN 25854 / CM716** (1080p60, audio USB intégré), mais compatible avec
n'importe quelle carte UVC.

HDMI in. Une fenêtre. Le son. Rien d'autre.

## Pourquoi

OBS, QuickTime ou une app de streaming complet, juste pour regarder le flux
d'une console ou d'un mini-PC branché en HDMI ? Non merci. CaptureView ouvre
une fenêtre, affiche l'image en 1080p60 avec le son, et c'est tout.

- **Preview GPU directe** via `AVCaptureVideoPreviewLayer` : les frames ne
  sont jamais copiées dans la mémoire de l'app (~1–4 % de CPU).
- **Audio dans une session séparée** (AVFoundation) : le son de la carte ne
  fait pas chuter le framerate vidéo.
- **UI native AppKit** : menus macOS, sélection de source / format / audio,
  volume + mute, compteur de fps, hot-plug.
- **Binaire < 1 Mo**, aucune dépendance lourde (pas de webview, FFmpeg,
  GStreamer…).
- **Réglages persistants** : dernière source, format, volume et mute
  restaurés au lancement.

## Prérequis

- macOS 12 ou plus récent
- Xcode Command Line Tools (`xcode-select --install`)
- Rust stable (1.85+)

## Build

```bash
./scripts/build-app.sh
open "dist/CaptureView.app"
```

Ou pour lancer sans bundle (les permissions sont alors attribuées au
terminal) :

```bash
cargo run --release
```

## Utilisation

1. Brancher la carte d'acquisition en USB (éviter les hubs USB 2.0 si
   possible), source HDMI connectée.
2. Au premier lancement, autoriser **Caméra** et **Microphone** dans
   Réglages Système › Confidentialité & Sécurité.
3. Choisir la source dans le menu **Source** (ou la popup en bas), le format
   dans **Format**, l'entrée audio dans **Audio**.
4. Le volume et le mute sont dans la barre en bas ; `⌘R` rafraîchit les
   sources, `⌘Q` quitte.

Au branchement/débranchement de la carte, les listes se rafraîchissent
automatiquement.

## Dépannage

| Symptôme | Cause probable |
|---|---|
| Image bloquée à 30 fps (ou 480p) | Carte derrière un hub/adaptateur : la carte est en USB 2.0 et doit compresser. Brancher directement. |
| `No signal` alors que la source est allumée | Source protégée HDCP (PS5 : désactiver HDCP), câble HDMI, ou résolution d'entrée > 4K30. |
| Preview noire, aucune frame | Autorisation Caméra refusée, ou carte déjà utilisée par OBS/QuickTime. |
| Pas de son | Sélectionner la bonne entrée dans le menu **Audio** ; vérifier que la source HDMI émet du PCM. |
| L'app ne trouve aucune carte | Vérifier `CAPTUREVIEW_LIST=1 ./target/release/captureview` (liste devices + formats) et les permissions. |

## Architecture

```
src/
├── app_delegate.rs   # cycle de vie app, menus, actions, état UI, hot-plug
├── capture.rs        # AVCaptureSession vidéo, énumération devices/formats, fps
├── audio.rs          # session audio séparée + AVCaptureAudioPreviewOutput
├── controls.rs       # barre de contrôle native (popups, slider, statut)
├── model.rs          # types partagés, sélection du meilleur format
├── prefs.rs          # NSUserDefaults (source/format/volume/mute)
└── preview_view.rs   # attachement de la preview layer à la NSView
```

La vidéo passe par `AVCaptureVideoPreviewLayer` : zéro copie en mémoire
applicative. Un `AVCaptureVideoDataOutput` léger ne sert qu'à compter les
frames (statut « No signal » et fps). L'audio utilise sa propre
`AVCaptureSession` avec `AVCaptureAudioPreviewOutput`, routée vers la sortie
système par défaut.

## Variables d'environnement de diagnostic

```bash
CAPTUREVIEW_LIST=1 cargo run --release            # liste devices vidéo/audio + formats
CAPTUREVIEW_DEVICE=USB cargo run --release        # force une source au démarrage
CAPTUREVIEW_AUDIO_TEST=<audio-device-id> ...      # teste une session audio (mute)
```
