"""Says hello to people who join, and answers !ping, !roll and !who.

    S2M_BOT_URL=ws://your-server:9988 S2M_BOT_TOKEN=s2mbot_... python welcome_bot.py
"""

import asyncio
import random

from s2m import Bot

bot = Bot()


@bot.on("Welcome")
async def ready(bot, d):
    await bot.status("Type !help")
    print("connected as", bot.people[bot.me]["nickname"])


@bot.on("ClientJoined")
async def hello(bot, person):
    if person["bot"]:
        return
    await bot.say({"Private": person["id"]}, f"Welcome to the server, {person['nickname']}! Type !help in any room.")


@bot.command("!help")
async def help_(bot, scope, msg, args):
    await bot.say(scope, "Commands: !ping, !roll [sides], !who")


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
