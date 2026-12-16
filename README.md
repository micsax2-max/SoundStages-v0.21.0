<p align="center">
  <img src="Main.png" alt="SoundStages v0.21.0 Main" width="800" />
</p>

# SoundStages v0.21.0

**SoundStages** is a fast, native, pure-Rust Digital Audio Workstation built for modern music production, orchestral mockups, notation, and local AI-assisted composition & performance — with **zero cloud dependencies**.

---

## Highlights

### Local AI Composition & Conducting (100% Offline)
- **AI Composer (Wuerfel Dual-AI)** — Powered by two local 10M Int8 (`Q8`) models (`wuerfel_10m_q8.mai` + `wuerfel_piano_10m_q8.mai`) and 14 composer/style DNA libraries (`Maestro`, `Fusion`, `Chopin`, `Bach`, `Beethoven`, `Debussy`, `Mendelssohn`, `Tchaikovsky`, `Puccini`, `Classical`, `Romantic`, `Baroque`, `Jazz`, `Ambient`). Sketch full arrangements, melodies, harmony/chords, or bass lines directly onto the Piano Roll in Replace, Layer, or Append mode.

<p align="center">
  <img src="AI.png" alt="SoundStages v0.21.0 AI" width="800" />
</p>

- **AI Conductor (Disklavier-Trained Micro-AI)** — Embedded ~960 KB `Q8` transformer trained on 10,000 real performance excerpts from 2,039 Yamaha Piano-e-Competition Disklavier recordings plus multi-instrument phrasing data. Adds natural phrase rubato, chord rolling, melodic voice-leading, phrase-arch dynamics, legato/breath shaping, and optional Tempo Map breathing.

### Studio Interface & Workflow
- **Logic-Inspired Studio UI** — Responsive top control bar, left Dual Channel Strip Inspector, collapsible/full-screen lower Mixer, global yellow Cycle Loop ribbon across arrangement and MIDI editors, and full Undo/Redo.
- **Piano Roll Editor** — Velocity editing tool, live note auditioning (click, place, drag, arrow keys), copy/cut/paste/repeat (`Cmd+C` / `Cmd+V` / `Cmd+D`), clickable playhead scrubbing, and direct `Composer` & `Conductor` buttons.

<p align="center">
  <img src="Score.png" alt="SoundStages v0.21.0 Score" width="800" />
</p>

- **Engraved Score Editor** — Embedded `LASSUS.TTF` music notation font, resizable window, Linear / Wrapped / Page views, Treble / Bass / Piano Grand Staff, automatic beaming & shared chord stems, mid-score Time Signature and Key Signature changes, live auditioning, and arrow-key pitch/time nudging.
- **Fade Tool & Flex Time-Stretching** — Interactive fade-in/fade-out wedges with continuous concave/linear/convex curve handles, plus pitch-preserving WSOLA Flex time-stretching that follows session tempo changes automatically.

<p align="center">
  <img src="Zone.png" alt="SoundStages v0.21.0 ZoneSampler" width="800" />
</p>

### Instruments & Effects
- **ZoneSampler** — Multi-sample instrument builder with vertical velocity stacking, Round Robin (`GroupRR`), color-coded keyswitches (automatable via NKSP scripting), Kontakt-inspired Performance view with drag-and-drop controls & wallpaper, `.scinst` compressed instrument packages, and **NKI import**.

<p align="center">
  <img src="EQ.png" alt="SoundStages v0.21.0 EQ" width="800" />
</p>

- **TriSynth** — 3-oscillator polyphonic synthesizer with live modulation and filter controls.
- **Studio Effects Suite** — Color-coded Channel EQ, Adaptive Limiter, Compressor, Multipressor, Pitch Correction, Chorus, DeEsser, Clip Distortion, Echo, Enveloper, Tremolo, Delay Designer, Noise Gate, and Room Simulator Reverb — plus VST3, CLAP, and AU plugin hosting.

---

## Downloads

| Platform | File | Notes |
|---|---|---|
| **macOS (Apple Silicon — M1 / M2 / M3 / M4)** | `SoundStages-0.21.0-macOS-AppleSilicon.zip` | Contains `SoundStages-macOS-AppleSilicon.app` with all AI models & fonts |
| **macOS (Intel — x86_64)** | `SoundStages-0.21.0-macOS-Intel.zip` | Contains `SoundStages-macOS-Intel.app` with all AI models & fonts |
| **Windows (64-bit x64)** | `SoundStages-0.21.0-Windows-x64-portable.zip` | Self-contained portable folder (`SoundStages.exe` + `assets/models/`) |

> **Everything needed to run is included** in each archive: the SoundStages app binary, embedded `LASSUS.TTF` score font, embedded Disklavier AI Conductor model, and both 10M Wuerfel AI Composer models (`wuerfel_10m_q8.mai` and `wuerfel_piano_10m_q8.mai`).

---

## How to Install

### macOS (Apple Silicon & Intel)
1. Download the `.zip` for your Mac (`AppleSilicon` for M-series Macs, or `Intel` for Intel Macs).
2. Double-click the `.zip` file to extract the `.app` bundle.
3. Drag `SoundStages-macOS-AppleSilicon.app` (or `SoundStages-macOS-Intel.app`) into your **Applications** folder (you can rename it to `SoundStages.app` if you like).
4. **First launch (macOS Gatekeeper):** Because this open-source build is not notarized with a paid Apple Developer certificate, macOS may show *"SoundStages cannot be opened because the developer cannot be verified."*
   - **Option A (Finder):** Control-click (right-click) the app → choose **Open** → click **Open** in the dialog.
   - **Option B (Terminal):** Run:
     ```bash
     xattr -cr /Applications/SoundStages*.app
     ```
   - After the first launch, SoundStages opens normally with a double-click.

### Windows (64-bit)
1. Download `SoundStages-0.21.0-Windows-x64-portable.zip`.
2. Right-click the `.zip` file → **Extract All…** to a folder of your choice (for example `C:\Apps\SoundStages\`).
3. **Keep the `assets` folder next to `SoundStages.exe`** so the Dual 10M AI Composer models load automatically:
   ```text
   SoundStages-0.21.0-Windows-x64-portable/
   ├── SoundStages.exe
   └── assets/
       └── models/
           ├── wuerfel_10m_q8.mai
           └── wuerfel_piano_10m_q8.mai
   ```
4. Double-click `SoundStages.exe` to launch.
5. **First launch (Windows SmartScreen):** If Windows Defender SmartScreen displays *"Windows protected your PC"*, click **More info** → **Run anyway**.

### Building from Source
Requires Rust 1.95+ (stable):
```bash
git clone <your-repo-url>
cd soundcraft-main
cargo build --release -p soundcraft
```
To build and package all three platforms (macOS Apple Silicon, macOS Intel, and Windows x64):
```bash
bash scripts/package_all.sh
```

---

## Quick Start: AI Composer & AI Conductor
1. Create or select an **Instrument** or **MIDI** track and open the **Piano Roll** (or choose **Window → AI Composer**).
2. In **AI Composer (Wuerfel Dual-AI)**:
   - Type a prompt (e.g. *"8-bar Chopin nocturne in E minor 6/8 at 72 bpm"*) or switch to **Style & Key Controls**.
   - Choose **Voices to Sketch** (`Full`, `Melody + Chords`, `Melody Only`, `Chords + Bass`, `Harmony / Chords Only`, or `Bass Only`) and click **Compose Sketch**.
3. Click **AI Conductor →** (or **Window → AI Conductor**):
   - Type a performance direction (e.g. *"romantic rubato, warm swell and slow down at the end"*) or click a Quick Style chip.
   - Click **Ask Micro-AI**, adjust **Intensity** or **Write Tempo Map**, and click **Conduct Clip** (full single-step Undo/Redo).

---

## Credits & License
- **Maintainer / Contributors**: `@micsax2-max` and the SoundStages / SoundCraft contributors.
- **AI Models**: Built with `micro-ai` and `AIEP` (`Gemini 4 Neon`).
- **License**: Dual-licensed under **MIT** (`LICENSE-MIT`) or **Apache-2.0** (`LICENSE-APACHE`).
