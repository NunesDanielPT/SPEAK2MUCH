"""DJ bot: plays a playlist in its voice room, in a loop, controlled from the chat.
Talk to it in its room's chat, in the server chat or in private; !help lists every
command and setting. The playlist, volume, loop, room and who may use it are kept in
/data (mount a volume there), and after a restart it carries on playing.

Environment (starting values; the chat can change them):
    MUSIC_ROOM    voice room it waits and plays in, e.g. "Lobby"
    DJ_VOLUME     starting volume 0-100 (default 30)
    BOT_CONTROL   groups that may use it, e.g. "SUPERADMIN,ADMIN" (default: everyone;
                  DJ_CONTROL works too)
    BOT_LANG      "pt" for Portuguese answers
    MUSIC_DIR     folder with music files (names work instead of links)
    DJ_STATE_FILE where to keep it all (default /data/dj.json, or dj.json)

Needs ffmpeg, and yt-dlp for links. Sound goes out as Opus packets (48 kHz, mono, 20 ms),
one per binary WebSocket frame.
"""

import asyncio
import json
import os
import random
import shutil

from s2m import L, Bot, parse_groups

MUSIC_DIR = os.path.expanduser(os.environ.get("MUSIC_DIR", "."))
STATE_FILE = os.environ.get(
    "DJ_STATE_FILE", "/data/dj.json" if os.path.isdir("/data") else "dj.json"
)

bot = Bot()
bot.title = L("DJ bot", "Bot DJ")
if not bot.control and not os.path.exists(bot._common_file()):
    bot.control = parse_groups(os.environ.get("DJ_CONTROL", ""))
state = {
    "room": os.environ.get("MUSIC_ROOM", ""),
    "playlist": [],  # [{"title": ..., "link": ...}]
    "pos": 0,
    "volume": int(os.environ.get("DJ_VOLUME", "30")),
    "loop": True,
    "playing": False,
}
player = None  # the task that plays the playlist
skip = asyncio.Event()  # next song
reload = asyncio.Event()  # same song, new volume


def load():
    try:
        with open(STATE_FILE) as f:
            d = json.load(f)
    except (OSError, ValueError):
        return
    d.pop("control", None)
    if not d.get("room"):
        d.pop("room", None)
    state.update(d)


def save():
    try:
        with open(STATE_FILE, "w") as f:
            json.dump(state, f)
    except OSError as e:
        print("could not save", STATE_FILE, e)


# ---------------------------------------------------------------- sound


def ogg_packets(data: bytearray):
    """Takes whole Opus packets out of an Ogg stream (as it arrives)."""
    out = []
    while len(data) >= 27:
        if data[:4] != b"OggS":
            i = data.find(b"OggS", 1)
            if i < 0:
                data.clear()
                break
            del data[:i]
            continue
        nseg = data[26]
        if len(data) < 27 + nseg:
            break
        lacing = data[27 : 27 + nseg]
        body = sum(lacing)
        if len(data) < 27 + nseg + body:
            break
        pos = 27 + nseg
        pkt = b""
        for l in lacing:
            pkt += bytes(data[pos : pos + l])
            pos += l
            if l < 255:
                out.append(pkt)
                pkt = b""
        del data[: 27 + nseg + body]
    return out


async def ytdlp(*args):
    p = await asyncio.create_subprocess_exec(
        "yt-dlp", *args, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL
    )
    out, _ = await p.communicate()
    return out.decode(errors="replace").strip().splitlines()


async def songs_for(arg):
    """[(title, link)] for a file, a link, or a playlist link."""
    path = os.path.join(MUSIC_DIR, arg)
    if os.path.isfile(path):
        return [(os.path.basename(path), path)]
    if not shutil.which("yt-dlp"):
        raise RuntimeError("yt-dlp isn't installed, so only files in MUSIC_DIR work")
    if "list=" in arg or "/playlist" in arg or "/sets/" in arg:
        lines = await ytdlp("--flat-playlist", "--print", "%(title)s\t%(url)s", arg)
        songs = [tuple(l.split("\t", 1)) for l in lines if "\t" in l]
        if songs:
            return songs
    lines = await ytdlp("--no-playlist", "--print", "title", arg)
    if not lines:
        raise RuntimeError("couldn't open that link")
    return [(lines[0], arg)]


async def stream_url(link):
    """Links expire, so the address to play is asked for right before playing."""
    if "://" not in link or os.path.isfile(link):
        return link
    lines = await ytdlp("-f", "bestaudio/best", "--no-playlist", "--get-url", link)
    if not lines:
        raise RuntimeError("couldn't open " + link)
    return lines[0]


async def play_one(title, src, start_at):
    """Plays from `start_at` seconds; returns where it stopped (None at the end)."""
    net = ["-reconnect", "1", "-reconnect_streamed", "1"] if "://" in src else []
    seek = ["-ss", f"{start_at:.2f}"] if start_at > 0 else []
    ff = await asyncio.create_subprocess_exec(
        "ffmpeg", "-loglevel", "error", *net, *seek, "-i", src,
        "-vn", "-af", f"volume={state['volume'] / 100:.2f}", "-ac", "1", "-ar", "48000",
        "-c:a", "libopus", "-b:a", "64k", "-frame_duration", "20", "-application", "audio",
        "-f", "ogg", "pipe:1",
        stdout=asyncio.subprocess.PIPE,
    )
    buf = bytearray()
    sent = 0
    clock = asyncio.get_running_loop()
    start = clock.time()
    header_left = 2  # OpusHead and OpusTags come first
    try:
        while True:
            if skip.is_set():
                return None
            if reload.is_set():
                return start_at + sent * 0.02
            chunk = await ff.stdout.read(4096)
            if not chunk:
                return None
            buf.extend(chunk)
            for p in ogg_packets(buf):
                if header_left:
                    header_left -= 1
                    continue
                wait = start + sent * 0.02 - clock.time()  # one packet every 20 ms
                if wait > 0:
                    await asyncio.sleep(wait)
                if skip.is_set() or reload.is_set():
                    break
                await bot.opus(p)
                sent += 1
    finally:
        if ff.returncode is None:
            ff.kill()


async def run_playlist():
    while state["playing"] and state["playlist"]:
        if state["pos"] >= len(state["playlist"]):
            if not state["loop"]:
                break
            state["pos"] = 0
        song = state["playlist"][state["pos"]]
        skip.clear()
        print("playing:", song["title"])
        await bot.playing(f"♪ {song['title']}"[:40])
        at = 0.0
        try:
            src = await stream_url(song["link"])
            while at is not None:
                reload.clear()
                at = await play_one(song["title"], src, at)
        except Exception as e:
            print("play:", e)
            await asyncio.sleep(2)
        if state["playing"]:
            state["pos"] += 1
            save()
    state["playing"] = False
    save()
    await bot.playing("")


def start_playing():
    global player
    state["playing"] = True
    save()
    if player is None or player.done():
        player = asyncio.create_task(run_playlist())


# ---------------------------------------------------------------- commands

load()
bot.add_standard_commands()
PL = L("Playlist", "Playlist")
SET = L("Settings", "Configuração")


@bot.on("Welcome")
async def ready(bot, d):
    await go_home()
    print("connected as", bot.people[bot.me]["nickname"], "-", len(state["playlist"]), "songs")
    if state["playing"] and state["playlist"]:
        start_playing()


async def go_home():
    if state["room"]:
        r = bot.room(state["room"])
        if r:
            await bot.join(r["id"])
        else:
            print(f"no room called {state['room']!r}")


async def add(scope, args, then_play):
    if not args:
        await bot.say(scope, L("Use !play <link or file name>", "Usa !play <link ou nome do ficheiro>"))
        return
    try:
        songs = await songs_for(args)
    except Exception as e:
        await bot.say(scope, L("Can't play that: ", "Não consigo tocar isso: ") + str(e))
        return
    for title, link in songs:
        state["playlist"].append({"title": title, "link": link})
    save()
    what = f"**{songs[0][0]}**" if len(songs) == 1 else L(f"{len(songs)} songs", f"{len(songs)} músicas")
    await bot.say(scope, L(f"Added {what} ({len(state['playlist'])} in the playlist)",
                           f"Adicionei {what} ({len(state['playlist'])} na playlist)"))
    if then_play and not state["playing"]:
        state["pos"] = len(state["playlist"]) - len(songs)
        start_playing()


@bot.command("!play", L("add a song or a YouTube playlist and start playing",
                        "junta uma música ou uma playlist do YouTube e começa a tocar"), "<link>", PL)
async def play_cmd(bot, scope, msg, args):
    await add(scope, args, True)


@bot.command("!add", L("add to the playlist without starting", "junta à playlist sem começar"), "<link>", PL)
async def add_cmd(bot, scope, msg, args):
    await add(scope, args, False)


@bot.command("!list", L("the playlist (▶ is playing)", "a playlist (▶ é a que está a tocar)"), "", PL, public=True)
async def list_cmd(bot, scope, msg, args):
    if not state["playlist"]:
        await bot.say(scope, L("The playlist is empty. !add <link>", "A playlist está vazia. !add <link>"))
        return
    lines = []
    for i, s in enumerate(state["playlist"][:40]):
        mark = "▶ " if state["playing"] and i == state["pos"] else ""
        lines.append(f"{i + 1}. {mark}{s['title']}")
    more = len(state["playlist"]) - 40
    if more > 0:
        lines.append(L(f"… and {more} more", f"… e mais {more}"))
    lines.append(L("Volume ", "Volume ") + str(state["volume"]) + " · loop " + onoff(state["loop"]))
    await bot.say(scope, "\n".join(lines))


@bot.command("!now", L("what's playing", "o que está a tocar"), "", PL, public=True)
async def now_cmd(bot, scope, msg, args):
    if state["playing"] and state["pos"] < len(state["playlist"]):
        await bot.say(scope, f"▶ **{state['playlist'][state['pos']]['title']}**")
    else:
        await bot.say(scope, L("Nothing playing.", "Não está a tocar nada."))


@bot.command("!remove", L("take song n out", "tira a música n"), "<n>", PL)
async def remove_cmd(bot, scope, msg, args):
    if not args.isdigit() or not 1 <= int(args) <= len(state["playlist"]):
        await bot.say(scope, L("Use !remove <number from !list>", "Usa !remove <número da !list>"))
        return
    i = int(args) - 1
    s = state["playlist"].pop(i)
    if i < state["pos"]:
        state["pos"] -= 1
    elif i == state["pos"] and state["playing"]:
        state["pos"] -= 1  # the player moves on to what is now at this spot
        skip.set()
    save()
    await bot.say(scope, L("Removed ", "Tirei ") + f"**{s['title']}**")


@bot.command("!clear", L("empty the playlist", "esvazia a playlist"), "", PL)
async def clear_cmd(bot, scope, msg, args):
    state["playlist"].clear()
    state["pos"] = 0
    state["playing"] = False
    skip.set()
    save()
    await bot.say(scope, L("Playlist emptied.", "Playlist vazia."))


@bot.command("!shuffle", L("mix the order", "baralha a ordem"), "", PL)
async def shuffle_cmd(bot, scope, msg, args):
    current = state["playlist"][state["pos"]] if state["playing"] and state["playlist"] else None
    random.shuffle(state["playlist"])
    if current:
        state["playlist"].remove(current)
        state["playlist"].insert(0, current)
        state["pos"] = 0
    save()
    await bot.say(scope, L("🔀 Shuffled", "🔀 Baralhada"))


@bot.command("!start", L("play the playlist", "toca a playlist"))
async def start_cmd(bot, scope, msg, args):
    if not state["playlist"]:
        await bot.say(scope, L("The playlist is empty. !add <link>", "A playlist está vazia. !add <link>"))
        return
    if state["pos"] >= len(state["playlist"]):
        state["pos"] = 0
    start_playing()
    await bot.say(scope, L("▶ Playing the playlist", "▶ A tocar a playlist"))


@bot.command("!stop", L("stop (the playlist stays)", "para (a playlist fica)"))
async def stop_cmd(bot, scope, msg, args):
    state["playing"] = False
    skip.set()
    save()
    await bot.say(scope, L("⏹ Stopped (the playlist stays: !start)", "⏹ Parei (a playlist fica: !start)"))


@bot.command("!skip", L("next song", "música seguinte"))
async def skip_cmd(bot, scope, msg, args):
    skip.set()


@bot.command("!volume", L("how loud, at once (also +10 / -10)", "o volume, na hora (também +10 / -10)"),
             "<0-100>")
async def volume_cmd(bot, scope, msg, args):
    a = args.replace(" ", "")
    try:
        v = state["volume"] + int(a) if a[:1] in "+-" and a[1:].isdigit() else int(a)
    except ValueError:
        await bot.say(scope, L(f"Volume {state['volume']}. Use !volume <0-100>",
                               f"Volume {state['volume']}. Usa !volume <0-100>"))
        return
    state["volume"] = max(0, min(100, v))
    save()
    reload.set()  # the song carries on from the same spot, at the new volume
    await bot.say(scope, f"🔊 Volume {state['volume']}")


@bot.command("!join", L("come to my voice room", "vem para a minha sala de voz"))
async def join_cmd(bot, scope, msg, args):
    who = bot.people.get(msg["from"])
    if who:
        await bot.join(who["channel_id"])


@bot.command("!home", L("back to its own room", "volta para a sala dele"))
async def home_cmd(bot, scope, msg, args):
    await go_home()


def onoff(v):
    return L("on", "ligado") if v else L("off", "desligado")


@bot.command("!loop", L("start again after the last song", "recomeça depois da última música"), "<on | off>", SET)
async def loop_cmd(bot, scope, msg, args):
    state["loop"] = args.lower() not in ("off", "no", "não", "nao", "0", "false")
    save()
    await bot.say(scope, "🔁 Loop " + onoff(state["loop"]))


@bot.command("!room", L("the voice room it lives and plays in", "a sala de voz onde fica e toca"), L("<room>", "<sala>"), SET)
async def room_cmd(bot, scope, msg, args):
    if not args:
        await bot.say(scope, L("Its room: ", "A sala dele: ") + (state["room"] or L("(none)", "(nenhuma)")))
        return
    r = bot.room(args)
    if r is None:
        await bot.say(scope, L(f"There's no room called **{args}**.", f"Não há nenhuma sala **{args}**."))
        return
    state["room"] = r["name"]
    save()
    await bot.join(r["id"])
    await bot.say(scope, L("Its room is now ", "A sala dele agora é ") + f"**{r['name']}**")


@bot.command("!config", L("show every setting", "mostra a configuração toda"), "", SET)
async def config_cmd(bot, scope, msg, args):
    lines = [
        L("**Room:** ", "**Sala:** ") + (state["room"] or L("(none)", "(nenhuma)")),
        f"**Volume:** {state['volume']}",
        f"**Loop:** {onoff(state['loop'])}",
        L("**Playlist:** ", "**Playlist:** ") + L(f"{len(state['playlist'])} songs", f"{len(state['playlist'])} músicas")
        + (L(" (playing)", " (a tocar)") if state["playing"] else ""),
        L("**Who can use me:** ", "**Quem me pode usar:** ") + (", ".join(sorted(bot.control)) or L("everyone", "todos")),
    ]
    await bot.say(scope, "\n".join(lines))


if __name__ == "__main__":
    asyncio.run(bot.run())
