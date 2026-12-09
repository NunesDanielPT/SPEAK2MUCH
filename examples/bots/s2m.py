"""A small helper for SPEAK2MUCH bots (Python 3.9+, `pip install websockets`).

The bot API speaks the app's own messages as JSON:
  * every server message arrives as JSON, e.g. {"Chat": {"scope": {"Channel": 3}, "msg": {...}}}
  * send app messages the same way, e.g. {"Chat": {"scope": "Server", "text": "hi", "image": null}}
  * binary frames are sound: one Opus packet each (48 kHz, mono, 20 ms)

This file keeps track of rooms and people and gives you a few shortcuts.
"""

import asyncio
import json
import os

import websockets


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

    # ------------------------------------------------------------ events
    def on(self, kind):
        """Decorator: @bot.on("Chat") async def f(bot, data): ..."""

        def wrap(f):
            self._handlers.setdefault(kind, []).append(f)
            return f

        return wrap

    def command(self, name):
        """Decorator for chat commands: @bot.command("!play") async def f(bot, scope, msg, args): ..."""

        def wrap(f):
            async def handler(bot, d):
                m = d["msg"]
                if m["from"] == bot.me:
                    return
                text = m["text"].strip()
                if text == name or text.startswith(name + " "):
                    await f(bot, d["scope"], m, text[len(name):].strip())

            self._handlers.setdefault("Chat", []).append(handler)
            return f

        return wrap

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
                        for h in self._handlers.get(kind, []):
                            asyncio.create_task(h(self, data))
            except (OSError, websockets.ConnectionClosed) as e:
                print("connection lost:", e, "- trying again in 5 s")
            await asyncio.sleep(5)
