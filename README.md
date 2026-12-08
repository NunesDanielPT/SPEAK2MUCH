<p align="center">
  <img src="docs/banner.png" alt="SPEAK2MUCH" width="100%">
</p>

<p align="center">
  <a href="https://github.com/NunesDanielPT/SPEAK2MUCH/releases/latest"><img src="https://img.shields.io/github/v/release/NunesDanielPT/SPEAK2MUCH?style=for-the-badge&color=7C5CFF&label=vers%C3%A3o" alt="versão"></a>
  <a href="https://github.com/NunesDanielPT/SPEAK2MUCH/actions"><img src="https://img.shields.io/github/actions/workflow/status/NunesDanielPT/SPEAK2MUCH/build.yml?style=for-the-badge&label=build" alt="build"></a>
  <img src="https://img.shields.io/badge/Rust-100%25-FF4D6D?style=for-the-badge&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/stream-P2P-22D3EE?style=for-the-badge" alt="P2P">
</p>

<p align="center">
  <b>Chat de voz com a estrutura do TeamSpeak 3 — mas leve, bonito e com partilha de ecrã directa entre PCs.</b><br>
  Servidor em Docker para Linux · cliente Windows com instalador e atualizações automáticas.
</p>

<p align="center">
  <a href="https://github.com/NunesDanielPT/SPEAK2MUCH/releases/latest"><b>⬇ Descarregar para Windows</b></a> ·
  <a href="#-servidor-em-2-minutos"><b>🐳 Montar o servidor</b></a> ·
  <a href="#-como-funciona"><b>🧠 Como funciona</b></a>
</p>

---

## 📸 Capturas

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/stream-p2p.png" alt="A ver uma transmissão P2P"><br><sub><b>A ver o ecrã de um amigo</b> — árvore de canais à esquerda, palco de vídeo à direita, chat em baixo.</sub></td>
    <td width="50%"><img src="docs/screenshots/transmitir.png" alt="Diálogo de transmissão"><br><sub><b>Transmitir</b> — predefinições, FPS, taxa de bits, áudio do sistema, privacidade e limite de espectadores.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/opcoes.png" alt="Opções"><br><sub><b>Opções</b> — as mesmas categorias do TeamSpeak 3, arrumadas.</sub></td>
    <td width="50%"><img src="docs/screenshots/inicio.png" alt="Ecrã inicial"><br><sub><b>Ecrã inicial</b> — com o mascote sempre pronto a gritar.</sub></td>
  </tr>
</table>

## ✨ O que faz

| | Funcionalidade | Detalhe |
|---|---|---|
| 🎤 | **Voz** | Opus 48 kHz, FEC contra perdas, jitter buffer por utilizador, volume por pessoa |
| 🧠 | **Som limpo** | Supressão de ruído **RNNoise** (rede neuronal), ganho automático, gate em 4 níveis |
| 🗣 | **Como transmites** | Carregar para falar (PTT), deteção de voz automática (IA) ou por limiar, ou contínuo |
| ⌨ | **Teclas globais** | Funcionam **a jogar**: PTT, silenciar, micro/som/ausente — aceita botões laterais do rato |
| 📺 | **Partilha de ecrã** | Escolhe **Aplicação** ou **Ecrã**, 360 → 1440 / Origem / Apresentação, 5–60 fps, áudio do sistema |
| ⇄ | **Sempre P2P** | O vídeo vai **directo de PC para PC** — o servidor nunca vê um único frame |
| 🔒 | **Privacidade** | Stream Pública · só o Canal · Privada (aprovas cada pedido) · limite de espectadores |
| # | **Canais** | Subcanais, passwords, limite de pessoas, temporários (somem quando vazios) e permanentes |
| 💬 | **Chat** | Servidor, canal e privado; cutucões; sons e piscar da barra de tarefas |
| 🔄 | **Atualiza sozinho** | Ao abrir, verifica as Releases do GitHub e instala a nova versão com um clique |
| 🪶 | **Leve** | Cliente com ~9 MB, servidor com poucos MB de RAM |

## 🧠 Como funciona

### Visão geral

```mermaid
flowchart LR
    subgraph PC_A["🖥️ PC do Daniel (Windows)"]
        A[SPEAK2MUCH]
    end
    subgraph PC_B["🖥️ PC do Rui (Windows)"]
        B[SPEAK2MUCH]
    end
    subgraph SRV["🐳 Servidor Linux (Docker)"]
        S[speak2much-server<br/>porta 9987 TCP+UDP]
    end

    A -- "TCP · canais, chat, sinalização" --> S
    B -- "TCP · canais, chat, sinalização" --> S
    A <-- "UDP · voz Opus" --> S
    B <-- "UDP · voz Opus" --> S
    A <== "UDP directo · vídeo H.264 + áudio<br/>(P2P, sem passar pelo servidor)" ==> B

    style S fill:#7C5CFF,color:#fff,stroke:#7C5CFF
    style A fill:#1B1D2B,color:#fff,stroke:#22D3EE
    style B fill:#1B1D2B,color:#fff,stroke:#22D3EE
```

- **Controlo (TCP)** — entrar, mudar de canal, chat, cutucões, quem está a transmitir.
- **Voz (UDP)** — o servidor reencaminha os pacotes de voz só para quem está no mesmo canal.
- **Stream (UDP P2P)** — o servidor apenas apresenta os dois PCs. A partir daí falam directamente.

### Como nasce uma ligação P2P (hole punching)

```mermaid
sequenceDiagram
    autonumber
    participant R as Rui (transmite)
    participant S as Servidor
    participant D as Daniel (vê)

    R->>S: UDP "olá" a partir do socket P2P
    D->>S: UDP "olá" a partir do socket P2P
    Note over S: fica a saber o IP:porta público<br/>de cada um (como a NAT os mostra)
    R->>S: StreamStart (Ecrã 1, 1080p, 30 fps)
    S-->>D: Rui está AO VIVO
    D->>S: StreamWatch(Rui)
    S-->>R: StreamPeer(Daniel, IP público + LAN, sessão)
    S-->>D: StreamPeer(Rui, IP público + LAN, sessão)
    par os dois "furam" a NAT ao mesmo tempo
        R->>D: punch
        D->>R: punch
    end
    Note over R,D: NAT aberta ✔ ligação directa
    R-)D: vídeo H.264 em fragmentos UDP
    R-)D: áudio Opus estéreo
    D-)R: pede keyframe se perder pacotes
```

### O caminho da tua voz

```mermaid
flowchart LR
    M[🎤 Microfone] --> RS[Resample<br/>48 kHz]
    RS --> NN[RNNoise<br/>tira ruído]
    NN --> AG[Ganho<br/>automático]
    AG --> G{PTT / VAD}
    G -- a falar --> OP[Opus<br/>20 ms]
    G -- calado --> X((silêncio))
    OP --> U[UDP ➜ servidor]
    U --> J[Jitter buffer<br/>por pessoa]
    J --> MX[Mistura estéreo]
    MX --> H[🎧 Auscultadores]

    style NN fill:#22D3EE,color:#000
    style OP fill:#7C5CFF,color:#fff
```

### O caminho do teu ecrã

```mermaid
flowchart LR
    C[Captura<br/>ecrã ou janela] --> Y[RGBA ➜ I420<br/>+ redimensionar]
    Y --> E[OpenH264<br/>taxa de bits fixa]
    E --> F[Fragmentos<br/>de 1150 bytes]
    F -->|UDP P2P| AS[Montagem<br/>por frame]
    AS --> DE[Descodificar<br/>H.264]
    DE --> T[Textura na GPU<br/>palco / ecrã inteiro]
    AS -. perdeu pacotes .-> K[pede keyframe]
    K -.-> E
```

### Atualizações automáticas

```mermaid
flowchart LR
    O[Abres a app] --> Q{GitHub:<br/>há versão nova?}
    Q -- não --> OK[segue normal]
    Q -- sim --> P[Aviso: Atualizar agora?]
    P --> DL[Descarrega o instalador]
    DL --> I[Instala em silêncio]
    I --> RE[Reabre já atualizada ✔]
```

> Para lançar uma versão nova basta subir o número em `Cargo.toml` (`version = "x.y.z"`) e fazer push para a `main`. O CI compila, cria a Release `vx.y.z` com o instalador e todos os clientes são avisados ao abrir.

---

## 🐳 Servidor em 2 minutos

A imagem é publicada automaticamente em `ghcr.io/nunesdanielpt/speak2much-server:latest`.

**Stack para o Portainer** (rede externa `networksv2026`) — também em [`docker-compose.yml`](docker-compose.yml):

```yaml
services:
  speak2much:
    image: ghcr.io/nunesdanielpt/speak2much-server:latest
    restart: unless-stopped
    environment:
      S2M_NAME: "SPEAK2MUCH"
      S2M_ADMIN_PASSWORD: "muda-isto"
    ports:
      - "9987:9987/tcp"
      - "9987:9987/udp"
    volumes:
      - speak2much-data:/data
    networks: [networksv2026]
volumes:
  speak2much-data:
networks:
  networksv2026:
    external: true
```

> Se o Portainer não conseguir fazer pull: *GitHub → Packages → speak2much-server → Package settings → Change visibility → Public*.

| Variável | Defeito | Para que serve |
|---|---|---|
| `S2M_PORT` | `9987` | Porta TCP **e** UDP |
| `S2M_NAME` | `SPEAK2MUCH Server` | Nome do servidor |
| `S2M_WELCOME` | `Bem-vindo ao SPEAK2MUCH!` | Mensagem de boas-vindas |
| `S2M_PASSWORD` | *(vazio)* | Password para entrar |
| `S2M_ADMIN_PASSWORD` | *(vazio = sem admins)* | Admin: canais permanentes, editar/apagar canais, expulsar e mover pessoas |
| `S2M_MAX_CLIENTS` | `64` | Máximo de pessoas ligadas |
| `S2M_DATA` | `/data` | Onde ficam os canais permanentes (`channels.json`) |

**Router:** abre/reencaminha **TCP e UDP 9987** para o servidor se quiseres que se liguem de fora de casa.

## 🖥️ Cliente Windows

1. Descarrega `SPEAK2MUCH-Setup-x.y.z.exe` da [última Release](https://github.com/NunesDanielPT/SPEAK2MUCH/releases/latest).
2. Instala — deixa marcado **"Permitir na Firewall"** (é o que deixa o P2P funcionar).
3. **Ligar** → IP do servidor, porta `9987` e o teu nickname.
4. Em **Ferramentas → Opções → Combinações de teclas** define o teu PTT.

## ❓ Perguntas rápidas

<details>
<summary><b>Porque é que a stream às vezes não liga?</b></summary>

O P2P precisa que pelo menos um dos lados tenha uma NAT "normal" (a maioria dos routers domésticos). Se os dois estiverem atrás de **NAT simétrica ou CGNAT** (algumas redes móveis/fibra partilhada), não há ligação directa e o SPEAK2MUCH avisa — não existe relay pelo servidor, por opção. Por VPN ou na mesma rede funciona sempre.
</details>

<details>
<summary><b>Quanto upload gasta a transmitir?</b></summary>

A taxa de bits escolhida **por espectador**. 1080p a 5000 kbps com 3 pessoas a ver ≈ 15 Mbps de upload.
</details>

<details>
<summary><b>A janela de um jogo aparece preta.</b></summary>

Alguns jogos em ecrã inteiro exclusivo não deixam capturar a janela — partilha o **Ecrã** em vez da Aplicação.
</details>

<details>
<summary><b>A voz é cifrada?</b></summary>

Ainda não (v0.2). Usa numa rede de confiança ou por VPN. Está planeado ChaCha20 com chave negociada na ligação.
</details>

## 🛠️ Compilar

```bash
cargo test -p s2m-proto -p speak2much-server   # servidor + teste ponta-a-ponta
cargo run  -p speak2much-server
cargo build -p speak2much --release            # cliente (precisa de CMake)
makensis installer/speak2much.nsi              # instalador
```

```
proto/    protocolo partilhado (TCP bincode + formatos UDP)
server/   tokio: controlo, relay de voz por canal, sinalização P2P
client/
  audio.rs     captura → RNNoise/AGC → VAD/PTT → Opus → UDP → jitter → mistura
  stream.rs    captura → I420 → OpenH264 → UDP P2P → montagem → descodificação
  updater.rs   verifica Releases do GitHub e instala
  hotkeys.rs   teclas globais (funciona a jogar)
  ui/          egui — layout TeamSpeak 3, ícones vectoriais, mascote
docs/brand/   mascote e ícones em SVG
```

<p align="center"><img src="docs/brand/mascot.png" width="120" alt="mascote"><br><sub>O macaco não tem paciência para lag. Nem tu devias ter.</sub></p>
