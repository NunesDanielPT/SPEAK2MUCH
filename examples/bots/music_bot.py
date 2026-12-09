"""A music bot: it plays songs in its voice room.

    !join            come to my room
    !play <link>     play a YouTube/SoundCloud/… link or a file in MUSIC_DIR (needs yt-dlp for links)
    !queue           what's next
    !skip            next song
    !stop            stop and clear the queue
    !volume <0-100>  how loud

Needs ffmpeg (and yt-dlp for links) installed:
    S2M_BOT_TOKEN=s2mbot_... MUSIC_DIR=~/Music python music_bot.py
    (MUSIC_ROOM="Music" makes it wait in that room from the start)

Sound goes out as Opus packets (48 kHz, mono, 20 ms), one per binary WebSocket frame.
"""

import asyncio
import os
import shutil
import struct

from s2m import Bot

MUSIC_DIR = os.path.expanduser(os.environ.get("MUSIC_DIR", "."))
MUSIC_ROOM = os.environ.get("MUSIC_ROOM", "")  # a voice room to wait in from the start
bot = Bot()
queue = []  # (title, source)
volume = 0.6
playing = None  # current task
skip = asyncio.Event()


def ogg_packets(data: bytearray):
    """Takes whole Opus packets out of an Ogg stream (as it arrives)."""
    out = []
    partial = b""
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
        partial = pkt  # a packet going on in the next page (rare with ffmpeg)
        del data[: 27 + nseg + body]
    return out, partial


async def source_for(arg):
    """A local file, or a link turned into a stream address by yt-dlp."""
    path = os.path.join(MUSIC_DIR, arg)
    if os.path.isfile(path):
        return os.path.basename(path), path
    if not shutil.which("yt-dlp"):
        raise RuntimeError("yt-dlp isn't installed, so only files in MUSIC_DIR work")
    p = await asyncio.create_subprocess_exec(
        "yt-dlp", "-f", "bestaudio", "--no-playlist", "--get-title", "--get-url", arg,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
    )
    out, _ = await p.communicate()
    lines = out.decode().strip().splitlines()
    if len(lines) < 2:
        raise RuntimeError("couldn't open that link")
    return lines[0], lines[1]


async def play(title, src):
    # links can drop: let ffmpeg reconnect (local files don't take these options)
    net = ["-reconnect", "1", "-reconnect_streamed", "1"] if "://" in src else []
    ff = await asyncio.create_subprocess_exec(
        "ffmpeg", "-loglevel", "error", *net, "-i", src,
        "-vn", "-af", f"volume={volume}", "-ac", "1", "-ar", "48000",
        "-c:a", "libopus", "-b:a", "64k", "-frame_duration", "20", "-application", "audio",
        "-f", "ogg", "pipe:1",
        stdout=asyncio.subprocess.PIPE,
    )
    await bot.playing(f"♪ {title}"[:40])
    buf = bytearray()
    sent = 0
    start = asyncio.get_running_loop().time()
    header_left = 2  # OpusHead and OpusTags come first
    try:
        while not skip.is_set():
            chunk = await ff.stdout.read(4096)
            if not chunk:
                break
            buf.extend(chunk)
            pkts, _ = ogg_packets(buf)
            for p in pkts:
                if header_left:
                    header_left -= 1
                    continue
                # keep time: one packet every 20 ms
                due = start + sent * 0.02
                wait = due - asyncio.get_running_loop().time()
                if wait > 0:
                    await asyncio.sleep(wait)
                if skip.is_set():
                    break
                await bot.opus(p)
                sent += 1
    finally:
        if ff.returncode is None:
            ff.kill()
        await bot.playing("")


async def player():
    global playing
    while queue:
        title, src = queue.pop(0)
        skip.clear()
        try:
            await play(title, src)
        except Exception as e:
            print("play:", e)
    playing = None


@bot.on("Welcome")
async def ready(bot, d):
    await bot.status("!play <link>")
    if MUSIC_ROOM:
        r = bot.room(MUSIC_ROOM)
        if r:
            await bot.join(r["id"])
        else:
            print(f"no room called {MUSIC_ROOM!r}")


@bot.command("!join")
async def join(bot, scope, msg, args):
    who = bot.people.get(msg["from"])
    if who:
        await bot.join(who["channel_id"])


@bot.command("!play")
async def play_cmd(bot, scope, msg, args):
    global playing
    if not args:
        await bot.say(scope, "Use !play <link or file name>")
        return
    try:
        title, src = await source_for(args)
    except Exception as e:
        await bot.say(scope, f"Can't play that: {e}")
        return
    queue.append((title, src))
    await bot.say(scope, f"Queued **{title}**" if playing else f"Playing **{title}**")
    if playing is None:
        playing = asyncio.create_task(player())


@bot.command("!queue")
async def queue_cmd(bot, scope, msg, args):
    await bot.say(scope, "Up next: " + (", ".join(t for t, _ in queue) or "nothing"))


@bot.command("!skip")
async def skip_cmd(bot, scope, msg, args):
    skip.set()


@bot.command("!stop")
async def stop_cmd(bot, scope, msg, args):
    queue.clear()
    skip.set()


@bot.command("!volume")
async def volume_cmd(bot, scope, msg, args):
    global volume
    if args.isdigit():
        volume = max(0, min(100, int(args))) / 100
        await bot.say(scope, f"Volume {int(volume * 100)} % (from the next song)")


if __name__ == "__main__":
    asyncio.run(bot.run())
