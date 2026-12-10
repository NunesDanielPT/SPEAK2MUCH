"""A small helper for SPEAK2MUCH bots (Python 3.9+, `pip install websockets`).

The bot API speaks the app's own messages as JSON:
  * every server message arrives as JSON, e.g. {"Chat": {"scope": {"Channel": 3}, "msg": {...}}}
  * send app messages the same way, e.g. {"Chat": {"scope": "Server", "text": "hi", "image": null}}
  * binary frames are sound: one Opus packet each (48 kHz, mono, 20 ms)

This file keeps track of rooms and people and gives you a few shortcuts: chat commands
with a built-in !help, and who may use them (BOT_CONTROL: group names, e.g.
"SUPERADMIN,ADMIN"; empty = everyone). BOT_LANG=pt makes the bots answer in Portuguese.
"""

import asyncio
import json
import os
import subprocess
import tempfile
import urllib.request

import websockets

LANG = os.environ.get("BOT_LANG", "en").lower()
ANSWER_BOTS = os.environ.get("BOT_ANSWER_BOTS", "") == "1"  # for testing bots with bots


def L(en, pt):
    """The text in the bot's language (BOT_LANG)."""
    return pt if LANG.startswith("pt") else en


def parse_groups(text):
    return {g.strip().upper() for g in (text or "").split(",") if g.strip()}


class Bot:
    def __init__(self, url=None, token=None):
        self.url = url or os.environ.get("S2M_BOT_URL", "ws://127.0.0.1:9988")
        self.token = token or os.environ.get("S2M_BOT_TOKEN", "")
        self.ws = None
        self.me = 0
        self.rooms = {}  # id -> room info
        self.people = {}  # id -> person info
        self.lobby = 0
        self.groups = {}  # id -> group info (name, power, ...)
        self._handlers = {}
        # who may use the commands (group names); empty = everyone
        self.control = parse_groups(os.environ.get("BOT_CONTROL", ""))
        # status next to its name, and its picture: set from the chat, kept in BOT_DATA_DIR
        self.data_dir = os.environ.get("BOT_DATA_DIR", "/data" if os.path.isdir("/data") else ".")
        self.default_status = "!help"
        self.custom_status = os.environ.get("BOT_STATUS", "")
        self.avatar_link = os.environ.get("BOT_AVATAR", "")
        self._load_common()
        self.title = "Bot"  # first line of !help
        self.help_notes = []  # extra lines at the end of !help
        self.commands = []  # (name, args, help, section, public)

    # ------------------------------------------------------------ events
    def on(self, kind):
        """Decorator: @bot.on("Chat") async def f(bot, data): ..."""

        def wrap(f):
            self._handlers.setdefault(kind, []).append(f)
            return f

        return wrap

    def command(self, name, help="", args="", section="", public=False):
        """Decorator for chat commands: @bot.command("!play", help="…", args="<link>")
        async def f(bot, scope, msg, args): ...

        Only people in `bot.control` groups may use it, unless public=True.
        `section` groups commands in !help (e.g. "Settings")."""

        def wrap(f):
            async def handler(bot, d):
                m = d["msg"]
                if m["from"] == bot.me:
                    return
                if (bot.people.get(m["from"]) or {}).get("bot") and not ANSWER_BOTS:
                    return  # never answer bots (no loops)
                text = m["text"].strip()
                if text.lower() == name or text.lower().startswith(name + " "):
                    if not public and not bot.allowed(m["from"]):
                        await bot.say(d["scope"], bot.only_text())
                        return
                    await f(bot, d["scope"], m, text[len(name):].strip())

            self._handlers.setdefault("Chat", []).append(handler)
            self.commands.append((name, args, help, section, public))
            return f

        return wrap

    def allowed(self, person_id):
        return not self.control or bool(self.group_names(person_id) & self.control)

    def only_text(self):
        return L("Only ", "Só ") + ", ".join(sorted(self.control)) + L(" can use this bot.", " podem usar este bot.")

    def help_text(self, person_id=None):
        """Every command, by section, plus who may use them."""
        out = [f"**{self.title}**"]
        sections = []
        for c in self.commands:
            if c[3] not in sections:
                sections.append(c[3])
        # general commands first, settings last
        settings = L("Settings", "Configuração")
        sections.sort(key=lambda x: (x != "", x == settings))
        for sec in sections:
            if sec:
                out.append(f"\n**{sec}**")
            for name, args, text, s_, public in self.commands:
                if s_ != sec:
                    continue
                line = f"`{name}{(' ' + args) if args else ''}`"
                if text:
                    line += f" — {text}"
                if public and self.control:
                    line += L(" *(everyone)*", " *(todos)*")
                out.append(line)
        out.append("")
        if self.control:
            who = ", ".join(sorted(self.control))
            out.append(L(f"Only {who} can use the commands", f"Só {who} podem usar os comandos")
                       + L(" (except the ones marked *everyone*).", " (menos os marcados *todos*)."))
            if person_id is not None and not self.allowed(person_id):
                out.append(L("You can't use them.", "Tu não os podes usar."))
        else:
            out.append(L("Everyone can use the commands.", "Toda a gente pode usar os comandos."))
        out.extend(self.help_notes)
        return "\n".join(out)

    # ------------------------------------------------------------ own settings
    def _common_file(self):
        return os.path.join(self.data_dir, "bot.json")

    def _avatar_file(self):
        return os.path.join(self.data_dir, "avatar.jpg")

    def _load_common(self):
        try:
            with open(self._common_file()) as f:
                d = json.load(f)
        except (OSError, ValueError):
            return
        if "control" in d:
            self.control = set(d["control"])
        self.custom_status = d.get("status", self.custom_status)

    def save_common(self):
        try:
            with open(self._common_file(), "w") as f:
                json.dump({"control": sorted(self.control), "status": self.custom_status}, f)
        except OSError as e:
            print("could not save", self._common_file(), e)

    @staticmethod
    def _picture(link):
        """Downloads a picture and makes a 256×256 JPEG of it (needs ffmpeg)."""
        req = urllib.request.Request(link, headers={"User-Agent": "Mozilla/5.0"})
        with urllib.request.urlopen(req, timeout=20) as r:
            data = r.read(10 * 1024 * 1024)
        with tempfile.TemporaryDirectory() as d:
            src, out = os.path.join(d, "in"), os.path.join(d, "out.jpg")
            with open(src, "wb") as f:
                f.write(data)
            subprocess.run(
                ["ffmpeg", "-loglevel", "error", "-y", "-i", src, "-frames:v", "1", "-vf",
                 "scale=256:256:force_original_aspect_ratio=increase,crop=256:256", "-q:v", "5", out],
                check=True, timeout=30,
            )
            with open(out, "rb") as f:
                return f.read()

    async def _apply_common(self):
        await self.send("SetStatus", text=self.custom_status or self.default_status)
        if self.avatar_link and not os.path.exists(self._avatar_file()):
            try:
                pic = await asyncio.to_thread(self._picture, self.avatar_link)
                with open(self._avatar_file(), "wb") as f:
                    f.write(pic)
            except Exception as e:
                print("BOT_AVATAR:", e)
        try:
            with open(self._avatar_file(), "rb") as f:
                await self.send("SetAvatar", data=list(f.read()))
        except OSError:
            pass

    def add_standard_commands(self, save=None):
        """!help, !control, !status and !avatar: every bot has them."""
        SET = L("Settings", "Configuração")

        @self.command("!help", L("this list", "esta lista"), public=True)
        async def help_(bot, scope, msg, args):
            await bot.say(scope, bot.help_text(msg["from"]))

        @self.command(
            "!control",
            L("who may use the bot: group names, or \"everyone\"",
              "quem pode usar o bot: nomes de grupos, ou \"todos\""),
            L("<GROUP,GROUP | everyone>", "<GRUPO,GRUPO | todos>"), SET,
        )
        async def control(bot, scope, msg, args):
            if not args:
                who = ", ".join(sorted(bot.control)) or L("everyone", "todos")
                await bot.say(scope, L("Who can use me: ", "Quem me pode usar: ") + who)
                return
            if args.lower() in ("everyone", "all", "todos", "off"):
                bot.control = set()
            else:
                new = parse_groups(args)
                known = {g["name"].upper() for g in bot.groups.values()}
                unknown = new - known
                if unknown:
                    await bot.say(scope, L("No such group: ", "Não há o grupo: ") + ", ".join(sorted(unknown)))
                    return
                if not (bot.group_names(msg["from"]) & new):
                    await bot.say(scope, L("Include one of your own groups, or you'd lock yourself out.",
                                           "Inclui um dos teus grupos, senão ficas tu de fora."))
                    return
                bot.control = new
            bot.save_common()
            who = ", ".join(sorted(bot.control)) or L("everyone", "todos")
            await bot.say(scope, L("Now these can use me: ", "Agora podem usar-me: ") + who)

        @self.command(
            "!status",
            L("the text next to its name (\"off\" = the usual one)",
              "o texto ao lado do nome (\"off\" = o normal)"),
            L("<text | off>", "<texto | off>"), SET,
        )
        async def status(bot, scope, msg, args):
            bot.custom_status = "" if args.lower() in ("", "off") else args[:60]
            bot.save_common()
            await bot.send("SetStatus", text=bot.custom_status or bot.default_status)
            await bot.say(scope, L("Status: ", "Estado: ") + (bot.custom_status or bot.default_status))

        @self.command(
            "!avatar",
            L("its picture, from an image link (\"off\" = none)",
              "a imagem dele, a partir de um link de imagem (\"off\" = nenhuma)"),
            L("<image link | off>", "<link da imagem | off>"), SET,
        )
        async def avatar(bot, scope, msg, args):
            if args.lower() == "off":
                try:
                    os.remove(bot._avatar_file())
                except OSError:
                    pass
                await bot.send("SetAvatar", data=[])
                await bot.say(scope, L("Picture removed.", "Imagem tirada."))
                return
            if not args.startswith(("http://", "https://")):
                await bot.say(scope, L("Use !avatar <link to an image> (PNG, JPEG, GIF, WebP)",
                                       "Usa !avatar <link de uma imagem> (PNG, JPEG, GIF, WebP)"))
                return
            try:
                pic = await asyncio.to_thread(bot._picture, args)
            except Exception as e:
                await bot.say(scope, L("Couldn't use that image: ", "Não consegui usar essa imagem: ") + str(e)[:120])
                return
            try:
                with open(bot._avatar_file(), "wb") as f:
                    f.write(pic)
            except OSError as e:
                print("could not save the picture", e)
            await bot.send("SetAvatar", data=list(pic))
            await bot.say(scope, L("New picture set.", "Imagem nova posta."))

    # ------------------------------------------------------------ actions
    async def send(self, kind, **fields):
        await self.ws.send(json.dumps({kind: fields} if fields else kind))

    async def say(self, scope, text):
        """scope: "Server", {"Channel": id} or {"Private": person_id}"""
        await self.send("Chat", scope=scope, text=text, image=None)

    async def post(self, room_id, title, text):
        """Posts in a text or announcement room (an announcement card there).
        A bot reads a room the way the app does, so it opens it first."""
        await self.send("ViewRoom", channel=room_id)
        r = self.rooms.get(room_id) or {}
        if r.get("kind") == "Info":
            await self.send(
                "Announce", channel=room_id, title=title[:120], text=text, image=None,
                images=[], color=None, pin=False, notify=False,
            )
        else:
            await self.say({"Channel": room_id}, (f"## {title}\n" if title else "") + text)

    async def say_in(self, room_name, text):
        r = self.room(room_name)
        if r:
            await self.say({"Channel": r["id"]}, text)

    async def join(self, room_id, password=""):
        await self.send("JoinChannel", channel_id=room_id, password=password)

    async def status(self, text):
        await self.send("SetStatus", text=text)

    async def playing(self, game):
        """Shows "Playing …" next to the bot's name (e.g. the song)."""
        await self.send("SetGame", game=game)

    async def opus(self, packet: bytes):
        await self.ws.send(packet)

    def room(self, name):
        name = name.lower().strip()
        for r in self.rooms.values():
            if r["name"].lower() == name:
                return r
        return None

    def group_names(self, person_id):
        """Names of the groups someone is in (upper case), e.g. {"ADMIN", "DJ"}."""
        p = self.people.get(person_id) or {}
        return {self.groups[g]["name"].upper() for g in p.get("groups", []) if g in self.groups}

    def my_room(self):
        p = self.people.get(self.me)
        return p["channel_id"] if p else self.lobby

    # ------------------------------------------------------------ running
    def _track(self, kind, d):
        if kind == "Welcome":
            self.me = d["client_id"]
            self.lobby = d["default_channel"]
            self.rooms = {r["id"]: r for r in d["channels"]}
            self.people = {p["id"]: p for p in d["clients"]}
            self.groups = {g["id"]: g for g in d.get("groups", [])}
        elif kind == "Groups":
            self.groups = {g["id"]: g for g in d}
        elif kind in ("ClientJoined", "ClientUpdated"):
            self.people[d["id"]] = d
        elif kind == "ClientLeft":
            self.people.pop(d["id"], None)
        elif kind in ("ChannelAdded", "ChannelUpdated"):
            self.rooms[d["id"]] = d
        elif kind == "ChannelRemoved":
            self.rooms.pop(d["id"], None)
        elif kind == "Channels":
            self.rooms = {r["id"]: r for r in d}

    async def run(self):
        """Connects and keeps reconnecting if the server goes away."""
        while True:
            try:
                async with websockets.connect(self.url, max_size=8 * 1024 * 1024) as ws:
                    self.ws = ws
                    await ws.send(json.dumps({"token": self.token}))
                    async for raw in ws:
                        if isinstance(raw, bytes):
                            continue
                        m = json.loads(raw)
                        if isinstance(m, dict) and "error" in m:
                            print("server says:", m["error"])
                            if m["error"] == "Wrong token":
                                return
                            continue
                        kind, data = (m, None) if isinstance(m, str) else next(iter(m.items()))
                        if kind == "Error":
                            print("server says:", (data or {}).get("message"))
                        self._track(kind, data)
                        if kind == "Welcome":
                            asyncio.create_task(self._apply_common())
                        for h in self._handlers.get(kind, []):
                            asyncio.create_task(h(self, data))
            except (OSError, websockets.ConnectionClosed) as e:
                print("connection lost:", e, "- trying again in 5 s")
            await asyncio.sleep(5)
