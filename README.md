# SPEAK2MUCH

Chat de voz estilo TeamSpeak, escrito em **Rust** — leve, com interface moderna e **partilha de ecrã/aplicação sempre P2P**.

- **Servidor**: Linux, Docker (imagem ~10 MB, poucos MB de RAM).
- **Cliente**: Windows, um único `.exe` (≈15 MB) com instalador.

## Funcionalidades

| | |
|---|---|
| 🎤 Voz | Opus 48 kHz, FEC contra perda de pacotes, jitter buffer por utilizador |
| 🧠 Processamento | Supressão de ruído RNNoise (4 níveis), ganho automático, gate de ruído |
| 🗣 Transmissão | Carregar para falar (PTT), VAD automático (IA) ou manual (limiar), ou contínuo |
| ⌨ Teclas globais | PTT, carregar para silenciar, alternar micro/som/ausente, parar stream (suporta botões 4/5 do rato) |
| 📺 Stream | Escolher **Aplicação** ou **Ecrã**, predefinições 360→1440/Origem/Apresentação, 5–60 fps, taxa de bits, áudio do sistema, limite de espectadores |
| 🔒 Privacidade da stream | Público · Canal · Privado (aprovas cada pedido) |
| ⇄ P2P | Vídeo e áudio vão **directos** entre PCs (UDP hole punching); o servidor só faz sinalização |
| # Canais | Árvore com subcanais, passwords, limite de utilizadores, canais temporários (apagados quando ficam vazios) e permanentes (admin) |
| 💬 Chat | Canal, servidor e mensagens privadas; cutucões (pokes) |
| 🪟 SO | Iniciar com o Windows, silenciar micro ao bloquear (Win+L), piscar a barra de tarefas |

---

## Servidor (Docker / Portainer)

A imagem é publicada automaticamente em `ghcr.io/nunesdanielpt/speak2much-server:latest`.

Stack para o Portainer (usa a rede externa `networksv2026`), também em [`docker-compose.yml`](docker-compose.yml):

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

> Se o pacote no GHCR ficar privado: *GitHub → Packages → speak2much-server → Package settings → Change visibility → Public*, ou faz login no Portainer com um token. Em alternativa troca `image:` por `build: .`.

### Variáveis

| Variável | Defeito | |
|---|---|---|
| `S2M_PORT` | `9987` | Porta TCP (controlo) **e** UDP (voz + registo P2P) |
| `S2M_NAME` | `SPEAK2MUCH Server` | Nome do servidor |
| `S2M_WELCOME` | `Bem-vindo ao SPEAK2MUCH!` | Mensagem de boas-vindas |
| `S2M_PASSWORD` | *(vazio)* | Password para entrar no servidor |
| `S2M_ADMIN_PASSWORD` | *(vazio = sem admins)* | Admin: cria canais permanentes, edita/apaga qualquer canal, expulsa e move utilizadores |
| `S2M_MAX_CLIENTS` | `64` | Máximo de clientes |
| `S2M_DATA` | `/data` | Onde fica o `channels.json` (canais permanentes) |

**Router:** reencaminha **TCP e UDP 9987** para o servidor se quiseres que se liguem de fora.

## Cliente (Windows)

1. Descarrega `SPEAK2MUCH-Setup-x.y.z.exe` em [Releases](../../releases) (ou nos artefactos das *Actions*).
2. Instala. O instalador pode criar a regra na Firewall (necessária para P2P), o atalho e o arranque com o Windows.
3. Abre → **Ligar** → IP/domínio do servidor, porta (`9987`) e **nickname**.

As teclas globais definem-se em ⚙ Definições → Combinações de teclas.

### Sobre o P2P

As streams nunca passam pelo servidor. Quando alguém clica em **🖥 AO VIVO**:

1. O servidor envia a cada lado o endereço público do outro (visto pelo servidor) e o endereço LAN.
2. Os dois lados disparam pacotes UDP "punch" para abrir a NAT.
3. O vídeo H.264 (OpenH264) e o áudio Opus estéreo vão directos de PC para PC.

Funciona em redes domésticas, na mesma LAN e por VPN. **Não funciona** quando os dois lados estão atrás de NAT simétrica ou CGNAT (algumas redes móveis), porque não há servidor de relay, por opção. Nesse caso o cliente mostra "Sem ligação P2P". Cada espectador recebe o seu próprio fluxo, por isso o upload de quem transmite multiplica pelo nº de espectadores.

---

## Compilar

```bash
# servidor + testes (Linux)
cargo test -p s2m-proto -p speak2much-server
cargo run -p speak2much-server

# cliente Windows (precisa de CMake para a libopus)
cargo build -p speak2much --release
makensis installer/speak2much.nsi
```

O CI (`.github/workflows/build.yml`) corre os testes, publica a imagem Docker no GHCR e gera o instalador. Uma tag `v*` cria uma Release com o instalador.

## Arquitectura

```
proto/   protocolo partilhado (bincode sobre TCP, formatos dos pacotes UDP)
server/  tokio: controlo TCP, relay de voz UDP por canal, sinalização P2P
client/
  audio.rs    cpal → RNNoise/AGC/gate → VAD/PTT → Opus → UDP;  UDP → Opus → jitter → mistura estéreo
  stream.rs   captura xcap → I420 → OpenH264 → fragmentos UDP P2P; montagem + descodificação
  net.rs      ligação TCP (tokio) com ping
  hotkeys.rs  GetAsyncKeyState (funciona a jogar)
  ui/         egui (tema "Aurora")
```

Tudo numa **única porta** (TCP controlo + UDP voz). O P2P usa portas UDP efémeras escolhidas por cada cliente.

## Limitações conhecidas (v0.1)

- O canal de voz UDP ainda não é cifrado (o controlo TCP também não). Usa VPN ou rede de confiança. *Planeado: ChaCha20 com chave negociada no Welcome.*
- "Áudio do sistema" usa o loopback do Windows: captura **todo** o som do PC, incluindo as vozes da própria chamada.
- A captura de janelas usa GDI/PrintWindow: alguns jogos em ecrã inteiro exclusivo aparecem pretos — nesse caso partilha o **Ecrã**.
- Ainda sem transferência de ficheiros nem sussurros (whispers).
