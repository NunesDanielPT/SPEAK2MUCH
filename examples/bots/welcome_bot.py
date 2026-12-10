"""Welcome bot: a private welcome for everyone who joins, the rules for people who come
for the first time, and a few fun commands. Everything can be set from the chat
(!help lists it all); the environment only gives the starting values.

    S2M_BOT_URL=ws://your-server:9988 S2M_BOT_TOKEN=s2mbot_... python welcome_bot.py

In the texts, {name} becomes the person's name and {server} the server's name.

    WELCOME_MESSAGE           private message to everyone who joins
    WELCOME_RULES             the rules, in private, the first time someone comes
    WELCOME_RULES_EVERY_TIME  "true": the rules on every visit
    WELCOME_NEW_IN_CHAT       a line in the server chat for first visits
    BOT_CONTROL               groups that may use the commands (default: everyone)
    BOT_LANG                  "pt" for Portuguese answers
    WELCOME_STATE_FILE        where settings are kept (default /data/welcome.json)
"""

import asyncio
import json
import os
import random
import time

from s2m import L, Bot

bot = Bot()
bot.title = L("Welcome bot", "Bot de boas-vindas")
bot.help_notes = [L("In the texts, {name} is the person and {server} the server.",
                    "Nos textos, {name} é a pessoa e {server} o servidor.")]

STATE_FILE = os.environ.get(
    "WELCOME_STATE_FILE",
    os.environ.get("WELCOME_SEEN_FILE", "/data/welcome.json" if os.path.isdir("/data") else "welcome.json"),
)
# the server marks when it first saw someone; this close to now means a first visit
FIRST_VISIT_SECONDS = 180

cfg = {
    "message": os.environ.get(
        "WELCOME_MESSAGE",
        L("Welcome to {server}, {name}! Type !help in any room.",
          "Bem-vindo ao {server}, {name}! Escreve !help em qualquer sala."),
    ),
    "rules": os.environ.get("WELCOME_RULES", "").strip(),
    "rules_every_time": os.environ.get("WELCOME_RULES_EVERY_TIME", "").lower() in ("1", "true", "yes"),
    "new_in_chat": os.environ.get("WELCOME_NEW_IN_CHAT", "").strip(),
}
seen = set()
server_name = "the server"


def load():
    try:
        with open(STATE_FILE) as f:
            d = json.load(f)
    except (OSError, ValueError):
        return
    if isinstance(d, list):  # older file: only who was seen
        seen.update(d)
        return
    seen.update(d.get("seen", []))
    cfg.update(d.get("cfg", {}))


def save():
    try:
        with open(STATE_FILE, "w") as f:
            json.dump({"cfg": cfg, "seen": sorted(seen)}, f)
    except OSError as e:
        print("could not save", STATE_FILE, e)


def fill(text, name):
    return text.replace("{name}", name).replace("{server}", server_name)


load()
bot.add_standard_commands()


@bot.on("Welcome")
async def ready(bot, d):
    global server_name
    server_name = d.get("server_name") or server_name
    # people already here when the bot starts count as seen (no rules for them)
    for p in d["clients"]:
        if not p.get("bot"):
            seen.add(p["identity"])
    save()
    print("connected as", bot.people[bot.me]["nickname"], "on", server_name)


async def greet(person_id, name, first):
    if cfg["message"]:
        await bot.say({"Private": person_id}, fill(cfg["message"], name))
    if cfg["rules"] and (first or cfg["rules_every_time"]):
        await asyncio.sleep(1)
        await bot.say({"Private": person_id}, fill(cfg["rules"], name))


@bot.on("ClientJoined")
async def hello(bot, person):
    if person.get("bot"):
        return
    ident = person["identity"]
    since = person.get("member_since") or 0
    first = ident not in seen and since > 0 and time.time() - since < FIRST_VISIT_SECONDS
    await greet(person["id"], person["nickname"], first)
    if first and cfg["new_in_chat"]:
        await bot.say("Server", fill(cfg["new_in_chat"], person["nickname"]))
    if first:
        print("first visit:", person["nickname"])
    seen.add(ident)
    save()


# ---------------------------------------------------------------- for everyone


@bot.command("!rules", L("the server's rules, in private", "as regras do servidor, em privado"), public=True)
async def rules(bot, scope, msg, args):
    if cfg["rules"]:
        await bot.say({"Private": msg["from"]}, fill(cfg["rules"], msg["from_name"]))
    else:
        await bot.say(scope, L("No rules set yet.", "Ainda não há regras."))


@bot.command("!ping", L("am I alive?", "estou vivo?"), section=L("Fun", "Diversão"))
async def ping(bot, scope, msg, args):
    await bot.say(scope, "pong 🏓")


@bot.command("!roll", L("roll a die (6 sides, or up to 1000)", "lança um dado (6 faces, ou até 1000)"),
             "[faces]", L("Fun", "Diversão"))
async def roll(bot, scope, msg, args):
    sides = int(args) if args.isdigit() and 1 < int(args) <= 1000 else 6
    await bot.say(scope, L(f"{msg['from_name']} rolled **{random.randint(1, sides)}** (d{sides})",
                           f"{msg['from_name']} tirou **{random.randint(1, sides)}** (d{sides})"))


@bot.command("!who", L("who is online", "quem está online"), section=L("Fun", "Diversão"))
async def who(bot, scope, msg, args):
    names = sorted(p["nickname"] for p in bot.people.values() if not p["bot"])
    await bot.say(scope, f"{len(names)} online: " + ", ".join(names))


# ---------------------------------------------------------------- settings

SET = L("Settings", "Configuração")


def onoff(v):
    return L("on", "ligado") if v else L("off", "desligado")


@bot.command("!config", L("show every setting", "mostra a configuração toda"), section=SET)
async def config(bot, scope, msg, args):
    none = L("(none)", "(nada)")
    lines = [
        L("**Welcome message:** ", "**Boas-vindas:** ") + (cfg["message"] or none),
        L("**Rules:** ", "**Regras:** ") + ("\n" + cfg["rules"] if cfg["rules"] else none),
        L("**Rules on every visit:** ", "**Regras em todas as visitas:** ") + onoff(cfg["rules_every_time"]),
        L("**Line in the server chat for first visits:** ", "**Aviso no chat do servidor (1.ª visita):** ")
        + (cfg["new_in_chat"] or none),
        L("**Who can use me:** ", "**Quem me pode usar:** ") + (", ".join(sorted(bot.control)) or L("everyone", "todos")),
    ]
    await bot.say(scope, "\n".join(lines))


@bot.command("!setwelcome", L("the private welcome everyone gets (\"off\" = none)",
                              "as boas-vindas em privado para todos (\"off\" = nenhuma)"), L("<text | off>", "<texto | off>"), SET)
async def set_welcome(bot, scope, msg, args):
    if not args:
        await bot.say(scope, L("Use !setwelcome <text> (or off)", "Usa !setwelcome <texto> (ou off)"))
        return
    cfg["message"] = "" if args.lower() == "off" else args
    save()
    await bot.say(scope, L("Welcome message saved.", "Boas-vindas guardadas.") if cfg["message"]
                  else L("No welcome message now.", "Sem boas-vindas a partir de agora."))


@bot.command("!setrules", L("the rules for first visits; several lines are fine (\"off\" = none)",
                            "as regras para a 1.ª visita; pode ter várias linhas (\"off\" = nenhumas)"),
             L("<text | off>", "<texto | off>"), SET)
async def set_rules(bot, scope, msg, args):
    if not args:
        await bot.say(scope, L("Use !setrules <text> (or off)", "Usa !setrules <texto> (ou off)"))
        return
    cfg["rules"] = "" if args.lower() == "off" else args
    save()
    await bot.say(scope, L("Rules saved.", "Regras guardadas.") if cfg["rules"]
                  else L("No rules now.", "Sem regras a partir de agora."))


@bot.command("!rulesevery", L("send the rules on every visit, not only the first",
                              "manda as regras em todas as visitas, não só na 1.ª"), "<on | off>", SET)
async def rules_every(bot, scope, msg, args):
    cfg["rules_every_time"] = args.lower() in ("on", "yes", "sim", "1", "true")
    save()
    await bot.say(scope, L("Rules on every visit: ", "Regras em todas as visitas: ") + onoff(cfg["rules_every_time"]))


@bot.command("!setnewcomer", L("a line in the server chat when someone comes for the first time",
                               "um aviso no chat do servidor quando alguém vem pela 1.ª vez"), L("<text | off>", "<texto | off>"), SET)
async def set_newcomer(bot, scope, msg, args):
    if not args:
        await bot.say(scope, L("Use !setnewcomer <text> (or off)", "Usa !setnewcomer <texto> (ou off)"))
        return
    cfg["new_in_chat"] = "" if args.lower() == "off" else args
    save()
    await bot.say(scope, L("Saved.", "Guardado."))


@bot.command("!test", L("send you the welcome and the rules, to see how they look",
                        "manda-te as boas-vindas e as regras, para veres como ficam"), section=SET)
async def test(bot, scope, msg, args):
    await greet(msg["from"], msg["from_name"], True)


if __name__ == "__main__":
    asyncio.run(bot.run())
