"""News bot: follows game updates and news feeds and posts each one in the room you pick.
Several rooms, several sources each: CS2 and WARDOGS patch notes in "Game News", tech
and investment headlines in "Investments", any website with an RSS feed anywhere.
!help lists every command and setting; all of it is kept in /data.

Sources:
    steam:730                    a game's Steam news and patch notes, by app id
    steam:Counter-Strike 2       ... or by name (the bot looks the id up)
    news:tech stocks             Google News headlines for those words
    https://site/feed.xml        any RSS or Atom feed

    !feed add Game News | steam:730
    !feed add Investments | news:investimento tecnologia

Environment (starting values; the chat can change them):
    FEEDS            one room per line: "Room: source, source" (used while none are saved)
    NEWS_EVERY_MIN   how often to look (default 30)
    NEWS_LANG        language:country for news: (default "pt-PT:PT", e.g. "en-US:US")
    BOT_CONTROL      groups that may use it (default: everyone; NEWS_CONTROL works too)
    BOT_LANG         "pt" for Portuguese answers
    NEWS_STATE_FILE  where to keep it all (default /data/news.json)

The first time it sees a source it posts only the newest item, so a room isn't flooded.
The bot's group must be able to write in those rooms ("Post announcements" for
announcement rooms).
"""

import asyncio
import email.utils
import html
import json
import os
import re
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

from s2m import L, Bot, parse_groups

STATE_FILE = os.environ.get(
    "NEWS_STATE_FILE", "/data/news.json" if os.path.isdir("/data") else "news.json"
)
UA = {"User-Agent": "Mozilla/5.0 (SPEAK2MUCH news bot)"}

bot = Bot()
bot.title = L("News bot", "Bot de notícias")
bot.default_status = "!help"
if not bot.control and not os.path.exists(bot._common_file()):
    bot.control = parse_groups(os.environ.get("NEWS_CONTROL", ""))
state = {
    "feeds": [],
    "seen": {},
    "every": max(5, int(os.environ.get("NEWS_EVERY_MIN", "30"))),
    "lang": os.environ.get("NEWS_LANG", "pt-PT:PT"),
}
  # feeds: [{"room", "source", "label"}]; seen: "room|source" -> [ids]
wake = asyncio.Event()
started = False


def load():
    try:
        with open(STATE_FILE) as f:
            state.update(json.load(f))
    except (OSError, ValueError):
        pass
    if not state["feeds"]:
        for line in os.environ.get("FEEDS", "").splitlines():
            # "Room: source, source" (the room ends at the first ": ")
            room, sep, sources = line.partition(": ")
            if not sep:
                continue
            for src in sources.split(","):
                if src.strip():
                    state["feeds"].append({"room": room.strip(), "source": src.strip(), "label": ""})


def save():
    try:
        with open(STATE_FILE, "w") as f:
            json.dump(state, f)
    except OSError as e:
        print("could not save", STATE_FILE, e)


# ---------------------------------------------------------------- sources


def get(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=20) as r:
        return r.read()


def clean(text, limit=400):
    text = re.sub(r"\[/?[a-z0-9=*]+\]", "", text or "")  # Steam's [b]…[/b] tags
    text = re.sub(r"<[^>]+>", " ", text)
    text = html.unescape(re.sub(r"\s+", " ", text)).strip()
    return text if len(text) <= limit else text[: limit - 1].rsplit(" ", 1)[0] + "…"


def steam_search(name):
    q = urllib.parse.quote(name)
    data = json.loads(get(f"https://store.steampowered.com/api/storesearch/?term={q}&l=english&cc=US"))
    return [(str(i["id"]), i["name"]) for i in data.get("items", [])]


def steam_items(app):
    url = f"https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={app}&count=5&maxlength=600&format=json"
    items = json.loads(get(url))["appnews"]["newsitems"]
    return [
        {"id": i["gid"], "title": i["title"], "text": clean(i.get("contents")), "link": i["url"], "ts": i["date"]}
        for i in items
    ]


def tag(e):
    return e.tag.rsplit("}", 1)[-1]


def child(e, name):
    for c in e:
        if tag(c) == name:
            return c
    return None


def feed_items(url):
    """RSS 2.0 and Atom."""
    root = ET.fromstring(get(url))
    out = []
    for e in root.iter():
        if tag(e) not in ("item", "entry"):
            continue
        title = (child(e, "title").text or "") if child(e, "title") is not None else ""
        link_el = child(e, "link")
        link = ""
        if link_el is not None:
            link = link_el.get("href") or (link_el.text or "")
        body = child(e, "description")
        if body is None:
            body = child(e, "summary")
        if body is None:
            body = child(e, "content")
        guid = child(e, "guid")
        if guid is None:
            guid = child(e, "id")
        date = child(e, "pubDate")
        if date is None:
            date = child(e, "updated")
        ts = 0
        if date is not None and date.text:
            try:
                ts = email.utils.parsedate_to_datetime(date.text).timestamp()
            except (TypeError, ValueError):
                ts = 0
        out.append(
            {
                "id": (guid.text if guid is not None and guid.text else link or title).strip(),
                "title": clean(title, 200),
                "text": clean(body.text if body is not None else ""),
                "link": link.strip(),
                "ts": ts,
            }
        )
    return out[:10]


def news_url(words):
    hl, _, gl = state["lang"].partition(":")
    gl = gl or "US"
    q = urllib.parse.quote(words)
    return f"https://news.google.com/rss/search?q={q}&hl={hl}&gl={gl}&ceid={gl}:{hl.split('-')[0]}"


def resolve(source):
    """Turns "steam:<name>" into "steam:<id>"; returns (source, label)."""
    kind, _, arg = source.partition(":")
    kind = kind.lower().strip()
    arg = arg.strip()
    if kind == "steam" and not arg.isdigit():
        found = steam_search(arg)
        if not found:
            raise RuntimeError(f"no Steam game called {arg!r}")
        return f"steam:{found[0][0]}", found[0][1]
    if kind == "steam":
        return f"steam:{arg}", ""
    if kind == "news":
        return f"news:{arg}", f"news about “{arg}”"
    if source.startswith(("http://", "https://", "file://")):
        return source, ""
    raise RuntimeError("use steam:<id or name>, news:<words> or a feed link")


def items_for(source):
    kind, _, arg = source.partition(":")
    if kind == "steam":
        return steam_items(arg)
    if kind == "news":
        return feed_items(news_url(arg))
    return feed_items(source)


# ---------------------------------------------------------------- posting


async def check(only_new=True):
    changed = False
    for f in list(state["feeds"]):
        room = bot.room(f["room"])
        if room is None:
            print(f"no room called {f['room']!r}")
            continue
        try:
            items = await asyncio.to_thread(items_for, f["source"])
        except Exception as e:  # network trouble: try next time
            print(f["source"], e)
            continue
        key = f"{f['room']}|{f['source']}"  # the same source can feed two rooms
        seen = state["seen"].setdefault(key, [])
        new = [i for i in items if i["id"] not in seen]
        first_time = not seen
        new.sort(key=lambda i: i["ts"])
        if first_time:
            new = new[-1:]  # only the newest, so the room isn't flooded
        for i in new:
            text = i["text"] + "\n" if i["text"] else ""
            if f.get("label"):
                text += f"*{f['label']}* · "
            text += i["link"]
            await bot.post(room["id"], i["title"], text[:1800])
            await asyncio.sleep(1)
        seen.extend(i["id"] for i in items if i["id"] not in seen)
        state["seen"][key] = seen[-300:]
        changed = True
    if changed:
        save()


async def loop():
    while True:
        await check()
        wake.clear()
        try:
            await asyncio.wait_for(wake.wait(), state["every"] * 60)
        except asyncio.TimeoutError:
            pass


# ---------------------------------------------------------------- commands

load()
bot.add_standard_commands()
FD = L("Feeds", "Fontes")
SET = L("Settings", "Configuração")


@bot.on("Welcome")
async def ready(bot, d):
    global started
    print("connected as", bot.people[bot.me]["nickname"], "-", len(state["feeds"]), "feeds")
    if not started:
        started = True
        asyncio.create_task(loop())


@bot.command("!feeds", L("everything it follows, numbered", "tudo o que segue, numerado"), "", FD, public=True)
async def feeds_cmd(bot, scope, msg, args):
    if not state["feeds"]:
        await bot.say(scope, L("Not following anything yet. !feed add <room> | steam:730",
                               "Ainda não segue nada. !feed add <sala> | steam:730"))
        return
    lines = [
        f"{n + 1}. **{f['room']}** ← {f['source']}" + (f" ({f['label']})" if f.get("label") else "")
        for n, f in enumerate(state["feeds"])
    ]
    await bot.say(scope, "\n".join(lines))


@bot.command("!feed", L("add <room> | steam:<id or name> · news:<words> · <RSS link> — "
                        "remove <n> — check (look now)",
                        "add <sala> | steam:<id ou nome> · news:<palavras> · <link RSS> — "
                        "remove <n> — check (ver já)"),
             "add … | remove <n> | check", FD)
async def feed_cmd(bot, scope, msg, args):
    action, _, rest = args.partition(" ")
    action = action.lower()
    if action == "add" and "|" in rest:
        room, _, source = (x.strip() for x in rest.partition("|"))
        if bot.room(room) is None:
            await bot.say(scope, L(f"There's no room called **{room}**.", f"Não há nenhuma sala **{room}**."))
            return
        try:
            source, label = await asyncio.to_thread(resolve, source)
        except Exception as e:
            await bot.say(scope, L("Can't follow that: ", "Não consigo seguir isso: ") + str(e))
            return
        state["feeds"].append({"room": room, "source": source, "label": label})
        save()
        await bot.say(scope, L("Following ", "A seguir ") + source + (f" ({label})" if label else "")
                      + L(" in ", " em ") + f"**{room}**.")
        wake.set()
    elif action == "remove" and rest.strip().isdigit():
        n = int(rest) - 1
        if 0 <= n < len(state["feeds"]):
            f = state["feeds"].pop(n)
            save()
            await bot.say(scope, L("Stopped following ", "Deixei de seguir ") + f"{f['source']}"
                          + L(" in ", " em ") + f"**{f['room']}**.")
    elif action == "check":
        wake.set()
        await bot.say(scope, L("Looking for news…", "À procura de novidades…"))
    else:
        await bot.say(scope, L("Use: !feed add <room> | <source>, !feed remove <n>, !feed check (see !help)",
                               "Usa: !feed add <sala> | <fonte>, !feed remove <n>, !feed check (vê o !help)"))


@bot.command("!steam", L("find a game's Steam number", "descobre o número de um jogo na Steam"),
             L("<game name>", "<nome do jogo>"), FD, public=True)
async def steam_cmd(bot, scope, msg, args):
    if not args:
        await bot.say(scope, L("Use !steam <game name>", "Usa !steam <nome do jogo>"))
        return
    try:
        found = await asyncio.to_thread(steam_search, args)
    except Exception as e:
        await bot.say(scope, L("Steam didn't answer: ", "A Steam não respondeu: ") + str(e))
        return
    if not found:
        await bot.say(scope, L("Nothing found.", "Não encontrei nada."))
        return
    await bot.say(scope, "\n".join(f"{name}: steam:{app}" for app, name in found[:5]))


@bot.command("!every", L("how often it looks for news, in minutes (5 or more)",
                         "de quanto em quanto tempo procura, em minutos (5 ou mais)"), L("<minutes>", "<minutos>"), SET)
async def every_cmd(bot, scope, msg, args):
    if not args.isdigit():
        await bot.say(scope, L(f"Every {state['every']} minutes. Use !every <minutes>",
                               f"De {state['every']} em {state['every']} minutos. Usa !every <minutos>"))
        return
    state["every"] = max(5, int(args))
    save()
    wake.set()
    await bot.say(scope, L(f"Looking every {state['every']} minutes.", f"Vou procurar de {state['every']} em {state['every']} minutos."))


@bot.command("!lang", L("language:country of the news: sources, e.g. pt-PT:PT, en-US:US, pt-BR:BR",
                        "língua:país das fontes news:, p. ex. pt-PT:PT, en-US:US, pt-BR:BR"), L("<lang:country>", "<língua:país>"), SET)
async def lang_cmd(bot, scope, msg, args):
    if ":" not in args:
        await bot.say(scope, L(f"Now {state['lang']}. Use e.g. !lang en-US:US", f"Agora {state['lang']}. Usa p. ex. !lang en-US:US"))
        return
    state["lang"] = args.strip()
    save()
    await bot.say(scope, "OK: " + state["lang"])


@bot.command("!config", L("show every setting", "mostra a configuração toda"), "", SET)
async def config_cmd(bot, scope, msg, args):
    lines = [
        L(f"**Feeds:** {len(state['feeds'])} (see !feeds)", f"**Fontes:** {len(state['feeds'])} (vê !feeds)"),
        L(f"**Looks every:** {state['every']} min", f"**Procura de:** {state['every']} em {state['every']} min"),
        L(f"**News language:** {state['lang']}", f"**Língua das notícias:** {state['lang']}"),
        L("**Who can use me:** ", "**Quem me pode usar:** ") + (", ".join(sorted(bot.control)) or L("everyone", "todos")),
    ]
    await bot.say(scope, "\n".join(lines))


if __name__ == "__main__":
    asyncio.run(bot.run())
