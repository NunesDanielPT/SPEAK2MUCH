"""DJ bot: plays a playlist in its voice room, in a loop, controlled from the chat.

Talk to it in its room's chat, in the server chat or in private:

    !play <link>      add a song (or a whole YouTube playlist) and start playing
    !add <link>       add to the playlist without starting
    !list             the playlist (▶ marks the song playing)
    !remove <n>       take song n out          !clear      empty the playlist
    !start            play the playlist         !stop       stop (the playlist stays)
    !skip             next song                 !now        what's playing
    !volume <0-100>   how loud, at once (also !volume +10 / -10)
    !loop on|off      start again after the last song (on by default)
    !shuffle          mix the order             !join       come to my room
    !home             back to MUSIC_ROOM

The playlist, volume and loop are kept in /data (mount a volume there), and after a
restart it carries on playing if it was playing.

Environment:
    MUSIC_ROOM    voice room it waits and plays in, e.g. "Lobby"
    DJ_VOLUME     starting volume 0-100 (default 30)
    DJ_CONTROL    groups that may control it, e.g. "SUPERADMIN,ADMIN,DJ" (default: everyone)
    MUSIC_DIR     folder with music files (names work instead of links)
    DJ_STATE_FILE where to keep the playlist (default /data/dj.json, or dj.json)

Needs ffmpeg, and yt-dlp for links. Sound goes out as Opus packets (48 kHz, mono, 20 ms),
one per binary WebSocket frame.
"""

import asyncio
import json
import os
import random
import shutil

from s2m import Bot

MUSIC_DIR = os.path.expanduser(os.environ.get("MUSIC_DIR", "."))
MUSIC_ROOM = os.environ.get("MUSIC_ROOM", "")
CONTROL = {g.strip().upper() for g in os.environ.get("DJ_CONTROL", "").split(",") if g.strip()}
STATE_FILE = os.environ.get(
    "DJ_STATE_FILE", "/data/dj.json" if os.path.isdir("/data") else "dj.json"
)

bot = Bot()
state = {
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
            state.update(json.load(f))
    except (OSError, ValueError):
        pass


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


def allowed(msg):
    return not CONTROL or bool(bot.group_names(msg["from"]) & CONTROL)


def dj(name):
    """A command only the DJ_CONTROL groups may use."""

    def wrap(f):
        async def guarded(bot, scope, msg, args):
            if not allowed(msg):
                await bot.say(scope, "Only " + ", ".join(sorted(CONTROL)) + " can control the DJ.")
                return
            await f(bot, scope, msg, args)

        return bot.command(name)(guarded)

    return wrap


@bot.on("Welcome")
async def ready(bot, d):
    load()
    await bot.status("!help for the DJ")
    if MUSIC_ROOM:
        r = bot.room(MUSIC_ROOM)
        if r:
            await bot.join(r["id"])
        else:
            print(f"no room called {MUSIC_ROOM!r}")
    print("connected as", bot.people[bot.me]["nickname"], "-", len(state["playlist"]), "songs")
    if state["playing"] and state["playlist"]:
        start_playing()


@bot.command("!help")
async def help_(bot, scope, msg, args):
    await bot.say(
        scope,
        "**DJ:** !play <link> · !add <link> · !list · !remove <n> · !clear · !start · !stop · "
        "!skip · !now · !volume <0-100> · !loop on|off · !shuffle · !join · !home",
    )


async def add(scope, args, then_play):
    if not args:
        await bot.say(scope, "Use !play <link or file name>")
        return
    try:
        songs = await songs_for(args)
    except Exception as e:
        await bot.say(scope, f"Can't play that: {e}")
        return
    for title, link in songs:
        state["playlist"].append({"title": title, "link": link})
    save()
    what = f"**{songs[0][0]}**" if len(songs) == 1 else f"{len(songs)} songs"
    await bot.say(scope, f"Added {what} ({len(state['playlist'])} in the playlist)")
    if then_play and not state["playing"]:
        state["pos"] = len(state["playlist"]) - len(songs)
        start_playing()


@dj("!play")
async def play_cmd(bot, scope, msg, args):
    await add(scope, args, True)


@dj("!add")
async def add_cmd(bot, scope, msg, args):
    await add(scope, args, False)


@bot.command("!list")
async def list_cmd(bot, scope, msg, args):
    if not state["playlist"]:
        await bot.say(scope, "The playlist is empty. !add <link>")
        return
    lines = []
    for i, s in enumerate(state["playlist"][:40]):
        mark = "▶ " if state["playing"] and i == state["pos"] else ""
        lines.append(f"{i + 1}. {mark}{s['title']}")
    more = len(state["playlist"]) - 40
    if more > 0:
        lines.append(f"… and {more} more")
    loop = "on" if state["loop"] else "off"
    await bot.say(scope, "\n".join(lines) + f"\nVolume {state['volume']} · loop {loop}")


@bot.command("!queue")
async def queue_cmd(bot, scope, msg, args):
    await list_cmd(bot, scope, msg, args)


@bot.command("!now")
async def now_cmd(bot, scope, msg, args):
    if state["playing"] and state["pos"] < len(state["playlist"]):
        await bot.say(scope, f"▶ **{state['playlist'][state['pos']]['title']}**")
    else:
        await bot.say(scope, "Nothing playing.")


@dj("!remove")
async def remove_cmd(bot, scope, msg, args):
    if not args.isdigit() or not 1 <= int(args) <= len(state["playlist"]):
        await bot.say(scope, "Use !remove <number from !list>")
        return
    i = int(args) - 1
    s = state["playlist"].pop(i)
    if i < state["pos"]:
        state["pos"] -= 1
    elif i == state["pos"] and state["playing"]:
        state["pos"] -= 1  # the player moves on to what is now at this spot
        skip.set()
    save()
    await bot.say(scope, f"Removed **{s['title']}**")


@dj("!clear")
async def clear_cmd(bot, scope, msg, args):
    state["playlist"].clear()
    state["pos"] = 0
    state["playing"] = False
    skip.set()
    save()
    await bot.say(scope, "Playlist emptied.")


@dj("!start")
async def start_cmd(bot, scope, msg, args):
    if not state["playlist"]:
        await bot.say(scope, "The playlist is empty. !add <link>")
        return
    if state["pos"] >= len(state["playlist"]):
        state["pos"] = 0
    start_playing()
    await bot.say(scope, "▶ Playing the playlist")


@dj("!stop")
async def stop_cmd(bot, scope, msg, args):
    state["playing"] = False
    skip.set()
    save()
    await bot.say(scope, "⏹ Stopped (the playlist stays: !start)")


@dj("!skip")
async def skip_cmd(bot, scope, msg, args):
    skip.set()


@dj("!volume")
async def volume_cmd(bot, scope, msg, args):
    a = args.replace(" ", "")
    try:
        v = state["volume"] + int(a) if a[:1] in "+-" and a[1:].isdigit() else int(a)
    except ValueError:
        await bot.say(scope, f"Volume {state['volume']}. Use !volume <0-100>")
        return
    state["volume"] = max(0, min(100, v))
    save()
    reload.set()  # the song carries on from the same spot, at the new volume
    await bot.say(scope, f"🔊 Volume {state['volume']}")


@dj("!loop")
async def loop_cmd(bot, scope, msg, args):
    state["loop"] = args.lower() not in ("off", "no", "0", "false")
    save()
    await bot.say(scope, "🔁 Loop on" if state["loop"] else "Loop off")


@dj("!shuffle")
async def shuffle_cmd(bot, scope, msg, args):
    current = state["playlist"][state["pos"]] if state["playing"] and state["playlist"] else None
    random.shuffle(state["playlist"])
    if current:
        state["playlist"].remove(current)
        state["playlist"].insert(0, current)
        state["pos"] = 0
    save()
    await bot.say(scope, "🔀 Shuffled")


@dj("!join")
async def join_cmd(bot, scope, msg, args):
    who = bot.people.get(msg["from"])
    if who:
        await bot.join(who["channel_id"])


@dj("!home")
async def home_cmd(bot, scope, msg, args):
    r = bot.room(MUSIC_ROOM) if MUSIC_ROOM else None
    if r:
        await bot.join(r["id"])


if __name__ == "__main__":
    asyncio.run(bot.run())
