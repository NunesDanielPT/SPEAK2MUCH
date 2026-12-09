"""Greets everyone who joins in a private message, sends the rules to people who come
for the first time, and answers !ping, !roll and !who.

    S2M_BOT_URL=ws://your-server:9988 S2M_BOT_TOKEN=s2mbot_... python welcome_bot.py

Everything it says can be changed with environment variables (any language works).
In the texts, {name} becomes the person's name and {server} the server's name.

    WELCOME_MESSAGE   private message to everyone who joins
                      (default: "Welcome to {server}, {name}! Type !help in any room.")
    WELCOME_RULES     private message with the rules, only the first time someone comes
                      (default: none). Several lines are fine.
    WELCOME_RULES_EVERY_TIME   "true": send the rules on every visit, not only the first
    WELCOME_NEW_IN_CHAT        a line for the server chat when someone comes for the
                               first time, e.g. "{name} joined for the first time 👋"
                               (default: none)
    WELCOME_SEEN_FILE  where to remember who already got the rules
                       (default: /data/welcome-seen.json if /data exists, else in memory)
"""

import asyncio
import json
import os
import random
import time

from s2m import Bot

bot = Bot()

MESSAGE = os.environ.get("WELCOME_MESSAGE", "Welcome to {server}, {name}! Type !help in any room.")
RULES = os.environ.get("WELCOME_RULES", "").strip()
RULES_EVERY_TIME = os.environ.get("WELCOME_RULES_EVERY_TIME", "").lower() in ("1", "true", "yes")
NEW_IN_CHAT = os.environ.get("WELCOME_NEW_IN_CHAT", "").strip()
SEEN_FILE = os.environ.get(
    "WELCOME_SEEN_FILE", "/data/welcome-seen.json" if os.path.isdir("/data") else ""
)
# the server marks when it first saw someone; this close to now means a first visit
FIRST_VISIT_SECONDS = 180

server_name = "the server"


def load_seen():
    if SEEN_FILE and os.path.exists(SEEN_FILE):
        try:
            with open(SEEN_FILE) as f:
                return set(json.load(f))
        except (OSError, ValueError):
            pass
    return set()


seen = load_seen()


def remember(identity):
    seen.add(identity)
    if SEEN_FILE:
        try:
            with open(SEEN_FILE, "w") as f:
                json.dump(sorted(seen), f)
        except OSError as e:
            print("could not save", SEEN_FILE, e)


def fill(text, person):
    return text.replace("{name}", person["nickname"]).replace("{server}", server_name)


@bot.on("Welcome")
async def ready(bot, d):
    global server_name
    server_name = d.get("server_name") or server_name
    # people already here when the bot starts count as seen (no rules for them)
    for p in d["clients"]:
        if not p.get("bot"):
            seen.add(p["identity"])
    await bot.status("Type !help")
    print("connected as", bot.people[bot.me]["nickname"], "on", server_name)


@bot.on("ClientJoined")
async def hello(bot, person):
    if person.get("bot"):
        return
    ident = person["identity"]
    since = person.get("member_since") or 0
    first = ident not in seen and since > 0 and time.time() - since < FIRST_VISIT_SECONDS
    if MESSAGE:
        await bot.say({"Private": person["id"]}, fill(MESSAGE, person))
    if RULES and (first or RULES_EVERY_TIME):
        await asyncio.sleep(1)
        await bot.say({"Private": person["id"]}, fill(RULES, person))
    if first and NEW_IN_CHAT:
        await bot.say("Server", fill(NEW_IN_CHAT, person))
    if first:
        print("first visit:", person["nickname"])
    remember(ident)


@bot.command("!help")
async def help_(bot, scope, msg, args):
    extra = ", !rules" if RULES else ""
    await bot.say(scope, f"Commands: !ping, !roll [sides], !who{extra}")


@bot.command("!rules")
async def rules(bot, scope, msg, args):
    if RULES:
        await bot.say({"Private": msg["from"]}, fill(RULES, {"nickname": msg["from_name"]}))


@bot.command("!ping")
async def ping(bot, scope, msg, args):
    await bot.say(scope, "pong 🏓")


@bot.command("!roll")
async def roll(bot, scope, msg, args):
    sides = int(args) if args.isdigit() and 1 < int(args) <= 1000 else 6
    await bot.say(scope, f"{msg['from_name']} rolled **{random.randint(1, sides)}** (d{sides})")


@bot.command("!who")
async def who(bot, scope, msg, args):
    names = sorted(p["nickname"] for p in bot.people.values() if not p["bot"])
    await bot.say(scope, f"{len(names)} online: " + ", ".join(names))


if __name__ == "__main__":
    asyncio.run(bot.run())
