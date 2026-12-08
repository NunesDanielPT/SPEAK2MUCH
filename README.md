<p align="center">
  <img src="docs/banner.png" alt="SPEAK2MUCH" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-100%25-FF4D6D?style=for-the-badge&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/screen_share-P2P-22D3EE?style=for-the-badge" alt="P2P">
  <img src="https://img.shields.io/badge/server-Docker-2496ED?style=for-the-badge&logo=docker&logoColor=white" alt="Docker">
  <img src="https://img.shields.io/badge/license-MIT-7C5CFF?style=for-the-badge" alt="MIT">
</p>

<p align="center">
  <b>Open-source voice chat for gamers: the lightness of TeamSpeak 3, a modern look, and screen sharing straight between PCs.</b><br>
  Self-hosted Linux server in Docker · Windows client with installer and automatic updates · English and Portuguese, ready for more languages.
</p>

<p align="center">
  <a href="../../releases/latest"><b>⬇ Download for Windows</b></a> ·
  <a href="#-run-a-server-in-2-minutes"><b>🐳 Run a server</b></a> ·
  <a href="#-how-it-works"><b>🧠 How it works</b></a> ·
  <a href="CONTRIBUTING.md"><b>🤝 Contribute</b></a>
</p>

---

## 📸 Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/stream-p2p.png" alt="Watching a P2P stream"><br><sub><b>Watching a friend's screen</b> — channel tree on the left, video stage on the right, chat below.</sub></td>
    <td width="50%"><img src="docs/screenshots/stream-dialog.png" alt="Stream dialog"><br><sub><b>Go live</b> — presets, FPS, bitrate, system audio, privacy and viewer limit.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/options.png" alt="Options"><br><sub><b>Options</b> — the TeamSpeak 3 categories, tidied up, with the language switch.</sub></td>
    <td width="50%"><img src="docs/screenshots/home.png" alt="Home screen"><br><sub><b>Home</b> — the mascot is always ready to yell.</sub></td>
  </tr>
</table>

## ✨ Features

| | Feature | Details |
|---|---|---|
| 🎤 | **Voice** | Opus 48 kHz, FEC against packet loss, per-user jitter buffer and volume |
| 🧠 | **Clean audio** | **RNNoise** noise suppression (neural network), automatic gain, 4-level gate |
| 🗣 | **Transmit modes** | Push to talk, AI voice activation, manual threshold, or continuous |
| ⌨ | **Global hotkeys** | Work **in game**: PTT, push to mute, toggle mic/sound/away — mouse side buttons supported |
| 📺 | **Screen sharing** | Pick an **application** or a **screen**, 360p → 1440p / original / presentation, 5–60 fps, system audio |
| ⇄ | **P2P** | Video goes **straight from PC to PC** — the server never sees a frame |
| 🔒 | **Privacy** | Public · same channel only · private (approve each request) · viewer limit |
| # | **Channels** | Sub-channels, passwords, user limits, temporary channels (removed when empty) and permanent ones |
| 💬 | **Chat** | Server, channel and private messages; pokes; sounds and taskbar flashing |
| 🌍 | **Languages** | English and Portuguese built in — add a language with a single JSON file |
| 🔄 | **Auto-update** | Checks GitHub Releases on start and installs the new version in one click |
| 🪶 | **Lightweight** | ~10 MB client, a few MB of RAM on the server |

## 🧠 How it works

### Overview

```mermaid
flowchart LR
    subgraph PC_A["🖥️ Alex's PC (Windows)"]
        A[SPEAK2MUCH]
    end
    subgraph PC_B["🖥️ Sam's PC (Windows)"]
        B[SPEAK2MUCH]
    end
    subgraph SRV["🐳 Linux server (Docker)"]
        S[speak2much-server<br/>one port, TCP + UDP]
    end

    A -- "TCP · channels, chat, signalling" --> S
    B -- "TCP · channels, chat, signalling" --> S
    A <-- "UDP · Opus voice" --> S
    B <-- "UDP · Opus voice" --> S
    A <== "direct UDP · H.264 video + audio<br/>(P2P, not through the server)" ==> B

    style S fill:#7C5CFF,color:#fff,stroke:#7C5CFF
    style A fill:#1B1D2B,color:#fff,stroke:#22D3EE
    style B fill:#1B1D2B,color:#fff,stroke:#22D3EE
```

- **Control (TCP)** — joining, switching channels, chat, pokes, who is streaming.
- **Voice (UDP)** — the server forwards voice packets only to people in the same channel.
- **Stream (P2P UDP)** — the server only introduces the two PCs. After that they talk directly.

### How a P2P connection is made (hole punching)

```mermaid
sequenceDiagram
    autonumber
    participant S1 as Sam (streams)
    participant SV as Server
    participant A1 as Alex (watches)

    S1->>SV: UDP "hello" from the P2P socket
    A1->>SV: UDP "hello" from the P2P socket
    Note over SV: learns each public IP:port<br/>(as their NAT shows it)
    S1->>SV: StreamStart (Screen 1, 1080p, 30 fps)
    SV-->>A1: Sam is LIVE
    A1->>SV: StreamWatch(Sam)
    SV-->>S1: StreamPeer(Alex, public + LAN address, session)
    SV-->>A1: StreamPeer(Sam, public + LAN address, session)
    par both sides punch the NAT at the same time
        S1->>A1: punch
        A1->>S1: punch
    end
    Note over S1,A1: NAT open ✔ direct connection
    S1-)A1: H.264 video in UDP fragments
    S1-)A1: stereo Opus audio
    A1-)S1: asks for a keyframe on packet loss
```

### Your voice, end to end

```mermaid
flowchart LR
    M[🎤 Microphone] --> RS[Resample<br/>48 kHz]
    RS --> NN[RNNoise<br/>removes noise]
    NN --> AG[Automatic<br/>gain]
    AG --> G{PTT / VAD}
    G -- talking --> OP[Opus<br/>20 ms]
    G -- quiet --> X((silence))
    OP --> U[UDP ➜ server]
    U --> J[Jitter buffer<br/>per person]
    J --> MX[Stereo mix]
    MX --> H[🎧 Headphones]

    style NN fill:#22D3EE,color:#000
    style OP fill:#7C5CFF,color:#fff
```

### Your screen, end to end

```mermaid
flowchart LR
    C[Capture<br/>screen or window] --> Y[RGBA ➜ I420<br/>+ resize]
    Y --> E[OpenH264<br/>fixed bitrate]
    E --> F[1150-byte<br/>fragments]
    F -->|P2P UDP| AS[Reassembly<br/>per frame]
    AS --> DE[H.264<br/>decode]
    DE --> T[GPU texture<br/>stage / fullscreen]
    AS -. lost packets .-> K[request keyframe]
    K -.-> E
```

### Automatic updates

```mermaid
flowchart LR
    O[App starts] --> Q{GitHub:<br/>newer release?}
    Q -- no --> OK[carry on]
    Q -- yes --> P[Prompt: update now?]
    P --> DL[Download the installer]
    DL --> I[Silent install]
    I --> RE[Reopens updated ✔]
```

> To ship a release, bump `version` in `Cargo.toml` and push to `main`. CI builds the installer, creates release `vX.Y.Z`, and every client built by CI is notified on its next start.

---

## 🐳 Run a server in 2 minutes

CI publishes the image to `ghcr.io/<owner>/speak2much-server:latest`, where `<owner>` is the GitHub account or organisation that builds the repository. You can also build it yourself from this repo.

```bash
git clone <this repository>
cd speak2much
cp .env.example .env      # edit the values
docker compose up -d
```

Everything is configured through environment variables (also usable in Portainer's stack editor):

| Variable | Default | Purpose |
|---|---|---|
| `S2M_IMAGE` | `speak2much-server:latest` | Image to run (or a published one from ghcr.io) |
| `S2M_PORT` | `9987` | Port for TCP **and** UDP |
| `S2M_NAME` | `SPEAK2MUCH Server` | Server name |
| `S2M_WELCOME` | `Welcome to SPEAK2MUCH!` | Welcome message |
| `S2M_PASSWORD` | *(empty)* | Password needed to join |
| `S2M_ADMIN_PASSWORD` | *(empty = no admins)* | Admins can create permanent channels, edit/delete channels, kick and move people |
| `S2M_MAX_CLIENTS` | `64` | Maximum number of connected people |
| `S2M_DATA` | `/data` | Where permanent channels are stored |
| `S2M_NETWORK` | *(unset)* | Optional existing Docker network to join (see `docker-compose.yml`) |

**Router:** forward **TCP and UDP** on `S2M_PORT` to the server if people connect from outside your network.

## 🖥️ Windows client

1. Download `SPEAK2MUCH-Setup-x.y.z.exe` from the [latest release](../../releases/latest).
2. Install it and keep **"Allow through the firewall"** ticked (that's what lets P2P work).
3. **Connect** → server address, port and your nickname.
4. Set your PTT key in **Tools → Options → Hotkeys**, and the language in **Appearance**.

## ❓ FAQ

<details>
<summary><b>Why doesn't a stream connect sometimes?</b></summary>

Direct P2P needs at least one side behind a "regular" NAT (most home routers). When both are behind **symmetric NAT or CGNAT** (some mobile and shared-fibre networks), or one player is on the same LAN as the server, the direct path can fail. A server relay fallback is planned for the next version, so streams always connect.
</details>

<details>
<summary><b>How much upload does streaming use?</b></summary>

The chosen bitrate **per viewer**. 1080p at 5000 kbps with 3 viewers ≈ 15 Mbps of upload.
</details>

<details>
<summary><b>A game window shows up black.</b></summary>

Some games in exclusive fullscreen can't be captured as a window — share the **screen** instead.
</details>

<details>
<summary><b>Is voice encrypted?</b></summary>

Not yet. Use it on a trusted network or over a VPN. ChaCha20 with a key negotiated at connection time is planned.
</details>

<details>
<summary><b>Can I translate the app?</b></summary>

Yes — copy `client/locales/pt.json`, translate the values and add one line to `client/src/i18n.rs`. See [CONTRIBUTING.md](CONTRIBUTING.md).
</details>

## 🛠️ Building

```bash
cargo test --workspace                # all tests, including the server end-to-end test
cargo run  -p speak2much-server
cargo build -p speak2much --release   # client (needs CMake)
makensis installer/speak2much.nsi     # installer
```

Set `S2M_UPDATE_REPO=<owner>/<repo>` at build time to enable update checks against your fork's releases (CI does this automatically).

```
proto/      shared protocol (TCP bincode + UDP packet formats)
server/     tokio: control, per-channel voice relay, P2P signalling
client/
  audio.rs     capture → RNNoise/AGC → VAD/PTT → Opus → UDP → jitter → mix
  stream.rs    capture → I420 → OpenH264 → P2P UDP → reassembly → decode
  i18n.rs      gettext-style translations (locales/*.json)
  updater.rs   checks GitHub Releases and installs updates
  hotkeys.rs   global hotkeys (work in game)
  ui/          egui interface, vector icons, mascot
docs/brand/   mascot and icons as SVG
```

## 📄 License

[MIT](LICENSE) © SPEAK2MUCH contributors

<p align="center"><img src="docs/brand/mascot.png" width="120" alt="mascot"><br><sub>The monkey has no patience for lag. Neither should you.</sub></p>
