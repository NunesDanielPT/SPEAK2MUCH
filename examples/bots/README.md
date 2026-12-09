# SPEAK2MUCH example bots

Small Python bots for the SPEAK2MUCH bot API. See the main README's **Bots** section for how to create a bot and get its token.

```bash
pip install websockets          # plus ffmpeg and yt-dlp for the music bot
export S2M_BOT_URL=ws://127.0.0.1:9988
export S2M_BOT_TOKEN=s2mbot_...
python welcome_bot.py
```

| File | What it is |
|---|---|
| `s2m.py` | A tiny helper: connects, keeps track of rooms and people, `@bot.command("!x")`, `say`, `join`, `opus` |
| `welcome_bot.py` | Private welcome to everyone who joins (`WELCOME_MESSAGE`), the rules the first time someone comes (`WELCOME_RULES`), optional line in the server chat for first visits (`WELCOME_NEW_IN_CHAT`); `!rules`, `!ping`, `!roll [sides]`, `!who`. `{name}` and `{server}` work in the texts |
| `music_bot.py` | DJ: a playlist in a loop in `MUSIC_ROOM`, all by chat — `!play`/`!add <link or YouTube playlist>`, `!list`, `!remove <n>`, `!clear`, `!start`, `!stop`, `!skip`, `!now`, `!volume <0-100 or ±n>` (at once), `!loop on/off`, `!shuffle`, `!join`, `!home`. Keeps the playlist in `/data`; `DJ_CONTROL` limits who controls it, `DJ_VOLUME` sets the start volume |
| `news_bot.py` | Posts news in the rooms you choose: `steam:<id or name>` (game patch notes), `news:<words>` (Google News, `NEWS_LANG`), any RSS/Atom link. `!feed add <room> \| <source>`, `!feeds`, `!feed remove <n>`, `!feed check`, `!steam <name>`; or `FEEDS` lines `Room: source, source`. Announcement rooms get cards |
| `game_news_bot.py` | (older, single room) Steam news for `NEWS_GAMES` (app ids, e.g. `730,570`) posted in `NEWS_ROOM` every `NEWS_EVERY_MIN` minutes |
| `Dockerfile` | Python + ffmpeg + yt-dlp; `docker run ... s2m-bots music_bot.py`. Published as `ghcr.io/nunesdanielpt/speak2much-bots` |

Welcome bot in a Compose stack, with the rules for first-timers:

```yaml
services:
  s2m-welcome-bot:
    image: ghcr.io/nunesdanielpt/speak2much-bots:latest
    restart: unless-stopped
    command: welcome_bot.py
    environment:
      S2M_BOT_URL: ws://speak2much:9988
      S2M_BOT_TOKEN: s2mbot_...
      WELCOME_MESSAGE: "Welcome to {server}, {name}! 👋"
      WELCOME_RULES: |
        **Rules**
        1. Be kind.
        2. No spam.
      WELCOME_NEW_IN_CHAT: "{name} joined for the first time 👋"
    volumes:
      - welcome-data:/data   # remembers who already got the rules
volumes:
  welcome-data:
```

DJ in the lobby and news in two rooms:

```yaml
services:
  s2m-dj:
    image: ghcr.io/nunesdanielpt/speak2much-bots:latest
    restart: unless-stopped
    command: music_bot.py
    environment:
      S2M_BOT_URL: ws://speak2much:9988
      S2M_BOT_TOKEN: s2mbot_...
      MUSIC_ROOM: Lobby
      DJ_VOLUME: "25"
      DJ_CONTROL: SUPERADMIN,ADMIN
    volumes: [dj-data:/data]
  s2m-news:
    image: ghcr.io/nunesdanielpt/speak2much-bots:latest
    restart: unless-stopped
    command: news_bot.py
    environment:
      S2M_BOT_URL: ws://speak2much:9988
      S2M_BOT_TOKEN: s2mbot_...
      NEWS_CONTROL: SUPERADMIN,ADMIN
      FEEDS: |
        Game News: steam:730, steam:1867240
        Tech: news:tech stocks
    volumes: [news-data:/data]
volumes:
  dj-data:
  news-data:
```

Writing your own: every server message is JSON (`{"Chat": {...}}`, `{"ClientJoined": {...}}`, …) and you send app messages the same way. Binary frames are sound — one Opus packet (48 kHz mono, 20 ms) each.
