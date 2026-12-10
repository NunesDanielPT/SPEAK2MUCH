"""Posts game news (from Steam) in a room, e.g. patch notes for CS2 and Dota 2.

    S2M_BOT_TOKEN=s2mbot_... NEWS_ROOM="news" NEWS_GAMES="730,570" python game_news_bot.py

NEWS_GAMES are Steam app ids (730 = Counter-Strike 2, 570 = Dota 2, 1172470 = Apex Legends).
The bot needs a group that may write in that room (for announcement rooms: "Post announcements").
"""

import asyncio
import json
import os
import re
import urllib.request

from s2m import Bot

ROOM = os.environ.get("NEWS_ROOM", "news")
GAMES = [g.strip() for g in os.environ.get("NEWS_GAMES", "730").split(",") if g.strip()]
EVERY = int(os.environ.get("NEWS_EVERY_MIN", "30")) * 60
SEEN_FILE = os.environ.get("NEWS_SEEN_FILE", "news_seen.json")

bot = Bot()
bot.title = "Game news bot"
bot.add_standard_commands()


def load_seen():
    try:
        with open(SEEN_FILE) as f:
            return set(json.load(f))
    except (OSError, ValueError):
        return set()


def save_seen(seen):
    with open(SEEN_FILE, "w") as f:
        json.dump(sorted(seen)[-500:], f)


def fetch(app):
    url = f"https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={app}&count=3&maxlength=300&format=json"
    with urllib.request.urlopen(url, timeout=20) as r:
        return json.load(r)["appnews"]["newsitems"]


def clean(text):
    text = re.sub(r"\[/?[a-z0-9=*]+\]", "", text)  # Steam's [b]…[/b] tags
    text = re.sub(r"<[^>]+>", "", text)
    return text.strip()


@bot.on("Welcome")
async def start(bot, d):
    asyncio.create_task(loop())


async def loop():
    seen = load_seen()
    first = not seen
    while True:
        room = bot.room(ROOM)
        if room is None:
            print(f"no room called {ROOM!r}")
        else:
            for app in GAMES:
                try:
                    items = await asyncio.to_thread(fetch, app)
                except Exception as e:  # network trouble: try next time
                    print("steam:", e)
                    continue
                for it in reversed(items):
                    if it["gid"] in seen:
                        continue
                    seen.add(it["gid"])
                    if first:
                        continue  # don't flood the room the first time
                    text = f"{clean(it.get('contents', ''))}\n{it['url']}"
                    await bot.post(room["id"], it["title"], text[:1500])
            save_seen(seen)
            first = False
        await asyncio.sleep(EVERY)


if __name__ == "__main__":
    asyncio.run(bot.run())
