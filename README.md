<p align="center">
  <img src="docs/banner.png" alt="SPEAK2MUCH" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-100%25-8B5129?style=for-the-badge&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/screen_share-P2P_%2B_relay-E34850?style=for-the-badge" alt="P2P">
  <img src="https://img.shields.io/badge/server-Docker-2496ED?style=for-the-badge&logo=docker&logoColor=white" alt="Docker">
  <img src="https://img.shields.io/badge/license-MIT-378EF0?style=for-the-badge" alt="MIT">
</p>

<p align="center">
  <b>Open-source voice chat for gamers: a tiny client, your own server, and live screen sharing that always connects.</b><br>
  Self-hosted Linux server in Docker · Windows client with installer and automatic updates · English and Portuguese, ready for more languages.
</p>

<p align="center">
  <a href="../../releases/latest"><b>⬇ Download for Windows</b></a> ·
  <a href="#-run-a-server-in-2-minutes"><b>🐳 Run a server</b></a> ·
  <a href="#-how-it-works"><b>🧠 How it works</b></a> ·
  <a href="#️-roadmap"><b>🗺️ Roadmap</b></a> ·
  <a href="CONTRIBUTING.md"><b>🤝 Contribute</b></a>
</p>

---

## 📸 Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/home.png" alt="Your servers"><br><sub><b>Your servers</b> — each server brings its own logo, animated banner, description and tags; players online and ping update live.</sub></td>
    <td width="50%"><img src="docs/screenshots/server.png" alt="Inside a server"><br><sub><b>Inside a server</b> — rooms with game banners and occupancy, profile photos, chat bubbles with pictures, the room's description on top.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/announcements.png" alt="Announcement room"><br><sub><b>Announcement rooms</b> — a pinned card with a cover picture, formatted text, a room link and a room card that joins the voice room. Light theme.</sub></td>
    <td width="50%"><img src="docs/screenshots/forum.png" alt="Forum room"><br><sub><b>Forum rooms</b> — a pinned post with cover and tags; edit, pin, close and delete on top, replies with formatting below.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/room-settings.png" alt="Room settings"><br><sub><b>Room settings</b> — type, icon, banner, description, password, slots, which groups see it, spacer variables.</sub></td>
    <td width="50%"><img src="docs/screenshots/server-settings.png" alt="Server settings"><br><sub><b>Server settings</b> — name, card, logo, banner, slots, groups and permissions, members, bans.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/player-menu.png" alt="Right-click a player"><br><sub><b>Right-click a player</b> — message, nudge, volume; and for admins: groups, player details, remove, ban.</sub></td>
    <td width="50%"><img src="docs/screenshots/onboarding.png" alt="First launch"><br><sub><b>First launch</b> — theme, language, photo, nickname, microphone, talk mode and your first server.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/files.png" alt="File room"><br><sub><b>File rooms</b> — a shared folder: upload with a button or by dragging files onto the window; you choose which groups may upload. Light theme.</sub></td>
    <td width="50%"><img src="docs/screenshots/groups.png" alt="Groups and permissions"><br><sub><b>Groups and permissions</b> — level, icon, colour and 22 permissions in sections; people can have several groups.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/overlay.png" alt="Game overlay"><br><sub><b>Game overlay</b> — a small see-through list over your game; whoever talks lights up blue. Corner, size, background and a show/hide key in Options.</sub></td>
    <td width="50%"><img src="docs/screenshots/friends.png" alt="Friends"><br><sub><b>Home while connected</b> — going back keeps you in the server (green card, voice bar at the bottom). Friends on the right: your ID to share, add someone by theirs, see where they are and what they play.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/profile.png" alt="Profile card"><br><sub><b>Profile card</b> — click a name: groups, the game they are playing, their room, member since, message, poke, add friend, volume.</sub></td>
    <td width="50%"><img src="docs/screenshots/chat-reply.png" alt="Reply and edit"><br><sub><b>Reply and edit</b> — right-click a message to reply to it; edit your own messages (or press ↑ in an empty box), marked <i>(edited)</i>.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/options.png" alt="Options"><br><sub><b>Options</b> — sections on the left, settings on the right; it reopens where you left it.</sub></td>
    <td width="50%"></td>
  </tr>
</table>

## ✨ Features

| | Feature | Details |
|---|---|---|
| 🎤 | **Voice** | Opus 48 kHz, FEC against packet loss, per-user jitter buffer and volume; a signal icon next to each person shows how good their connection is (ping and loss on hover) |
| 🧠 | **Clean audio** | **RNNoise** noise suppression (neural network), **echo cancellation** (WebRTC AEC3, for speakers instead of a headset), automatic gain, 4-level gate |
| 🗣 | **Transmit modes** | Push to talk, AI voice activation, manual threshold, or continuous; a room can require **push-to-talk** for everyone in it |
| ⌨ | **Global hotkeys** | Work **in game**: PTT, push to mute, toggle mic/sound/away — mouse side buttons supported |
| 🗂 | **Server list** | As a list or a **grid** of cards that lift when you point at them; each with logo, animated GIF/WebP banner, description, tags, players and ping — served by the server, cached by the client |
| 📺 | **Screen sharing** | Pick an **application** or a **screen**, 360p → 1440p / original / presentation, 5–60 fps, system audio |
| ⇄ | **P2P + relay** | Video goes **straight from PC to PC**; if that fails within 3 s it is forwarded through your server, so a live always starts |
| 🔒 | **Live privacy** | Private by default (you approve each viewer) · friends only · same room only · viewer limit. Lives are never public |
| # | **Rooms** | Voice, announcement, forum and **file** rooms (every voice room has its own chat); **closed rooms** nobody enters (titles, dividers), **away rooms** that mute your mic and sound while you're in them, and **rooms to listen in** where only the groups you pick can talk (everyone else only hears; SUPERADMIN and bots always can); drag rooms to reorder them or put one inside another; sub-rooms, passwords, slots, icons, game banners with occupancy, rooms only some groups can see |
| ➖ | **Spacers** | `[cspacer]` / `[lspacer]` / `[rspacer]` / `[*spacer]` titles with live variables: `{online}`, `{max}`, `{name}`, `{ip}`, `{uptime}`, `{time}`, and `{rotate:A\|B\|C}` messages that take turns |
| 👥 | **Groups** | SUPERADMIN, ADMIN, MOD, SUPER-USER, USER plus your own groups, with icons, name colours, levels and 22 permissions (move, kick, ban, drag rooms, file rooms, invites, audit log…); people can have several groups and get the permissions of all of them; the first SUPERADMIN uses a one-time key from the server log |
| 🛡 | **Moderation** | Right-click a player: message, nudge, silence for you, per-player volume; admins can bring them to their room, remove them, and see **player details** (device, IP, ping, loss, traffic) — hidden from everyone else |
| 🔊 | **Sounds** | A chime when someone starts watching your live, plus join/leave, message, mention and poke sounds — or **your own WAV files** for any of them |
| 💬 | **Chat** | Server, room and private chats with history (the server chat is read by all and written by the groups you allow; joins and leaves show only to those allowed; the open chat follows the room you're in; admins can clear a room's whole chat), **bold**/*italic*/spoilers and the rest of the [formatting](#formatting), date separators, profile photos, pictures, reactions, link previews made by the server, `#room` links, unread counters |
| 📁 | **File rooms** | Shared folders: upload (button or drag and drop), download to your Downloads folder, rename, delete; per-room upload groups, size limit and total space set by the server |
| 📣 | **Community** | Announcement rooms and forums with a full post editor: formatting bar, live preview, cover and extra pictures, colours, tags, pin, close, notify, room links that open or join rooms — see [Announcements and forums](#-announcements-and-forums) |
| ✅ | **Rules to enter** | New people see only the rules room (or every room blurred and locked) until they click *I accept the rules*; then they get the group you choose |
| 📊 | **Performance overlay** | FPS, frame times, CPU (load and clock), GPU (load, temperature, memory) and RAM in a thin see-through bar or a small box over your game, like Steam's or Afterburner's; pick what shows, where and how big, with a live preview. FPS comes from Windows' own graphics events (the installer can give your user the right to read them), GPU numbers from the NVIDIA driver or Windows' counters. Nothing is injected into the game |
| 👤 | **Profiles** | Several people on one PC: each profile has its own identity and friend ID, servers, friends, photo and settings, like its own PC. Switch from the button at the top of the home screen; it can ask *Who's using SPEAK2MUCH?* at start |
| 🎮 | **Game overlay** | A see-through, click-through list over your game with who is in your room; the one talking lights up blue. It shows only while a game is in front (a known game or any full-screen program), never on the desktop, and stays a few seconds through a notification or a loading screen. Its opacity covers the whole list. Not injected into the game, so it is safe with anti-cheats |
| 🐒 | **Tray icon** | The monkey next to the clock: blue while you talk, crossed out when muted; right-click to mute the mic or speakers, or quit. Closing the window keeps voice running in the tray |
| 👋 | **Friends** | Everyone gets a friend ID like `#12345678`. Send a request by ID or from someone's profile card; once they accept, you are friends on both sides. The home screen shows which friends are online, where and what they are playing — see [Friends without a central server](#-friends-without-a-central-server) |
| 🔙 | **Stay connected** | Going back to your server list keeps you in the server: its card turns green with *Open* and *Leave*, and a bar at the bottom keeps mic, speakers and the way back at hand |
| 🪪 | **Profile card** | Click a name: groups, *Playing VALORANT*, room, member since, message, poke, add friend, volume |
| 🕹 | **Game status** | *Playing X* next to your name for known games (only the game's name is sent; can be turned off) |
| 🔗 | **Invite links** | `speak2much://` links that add the server and let people in (even past the password), with expiry, use limits, a starting room and a group — see [Invite links](#invite-links) |
| 📜 | **Audit log and backups** | Who kicked, banned, moved, changed rooms or groups; daily zip backups of everything the server keeps — see [Backups](#backups) |
| 🤖 | **Bots** | Bot accounts with a token and a WebSocket JSON API; they talk in chat, join rooms and play music. Examples: music, game news, welcome — see [Bots](#-bots) |
| 🔎 | **Search** | Ctrl+K (or the magnifier) finds rooms, people and old messages from every room you can see |
| @ | **Mentions** | Type `@` for a list of names (Tab picks one). The person gets a sound and a notice and the message stands out; admins can use `@everyone` |
| 💭 | **Custom status** | Click your name: *In a meeting*, *Back soon* or your own words, cleared after 30 min, 1 h, 4 h or never. Shows in the user list and on your profile card |
| ✏ | **Reply, edit, paste** | Reply to a message, edit your own (↑ edits the last one), paste a picture with Ctrl+V |
| 🪟 | **Live in its own window** | Pop a live out into its own window, e.g. on your second screen |
| 🖥️ | **Several lives at once** | Watch more than one live side by side; double-click one and it fills the stage with the others small in a corner. When you go live you get a preview of exactly what you are sending (and a sound when it starts and ends). Lives stay above the chat, which never covers them |
| ⚙️ | **Change a live without stopping it** | The gear on the red LIVE bar (or on your preview) opens the same settings as when you start: quality, frame rate, bitrate, sound, privacy, even another screen or window. Viewers keep watching |
| 🎮 | **Smooth game lives** | On Windows, screens are captured by the GPU (DXGI desktop duplication) instead of copying pixels through GDI, games in fullscreen included; grabbing and encoding run side by side, and 30–60 fps lives use the encoder's fast mode |
| 🟩 | **No flicker on NVIDIA** | NVIDIA drivers show OpenGL windows through a DXGI swapchain by default, which flickers black while the screen is captured. The installer (and the app, once per version) sets *Vulkan/OpenGL present method: Prefer native* in the driver profile of `speak2much.exe` only; if that needs admin rights, the share window offers a one-click fix |
| 📶 | **Fast file transfers you can stop** | Uploads keep enough on the way to fill a gigabit LAN; the app shows speed (MB/s and Mbit/s) and time left, and ✕ stops an upload or download |
| 🚦 | **Network use and limits in the panel** | A *Network* tab per server: what comes in and goes out now, file transfers against their limits, a table of all servers, and a day-by-day table. `S2M_FILES_DOWN_MBPS` / `S2M_FILES_UP_MBPS` cap all file downloads / uploads together, so one big download doesn't use the whole connection |
| 🖱️ | **Drag people to rooms** | Admins who can move people just drag someone's name onto another voice room |
| 🏠 | **Pages and chat dock** | On computers: voice rooms on the left, then a column with the community's **pages** — announcement rooms, chats, forums, file rooms — each card showing what's new; the server's **cover** (best 1200 × 150 px, shown whole) across the top; the open page; and at the bottom a **chat dock** with every chat (the voice room you're in, the server chat, private chats, friends) that folds away with one click and follows you from room to room. Admins **arrange the pages** (drag, sections, hide), pick the **welcome page** newcomers see first and the page that opens when people come back |
| 📣 | **Alerts** | Admins send everyone online a message that pops up with a sound and stays at the top of the chat until each person closes it |
| 🚪 | **Start room** | In **Server settings** pick the voice room everyone lands in when they connect (any open voice room: no password, visible to all, not AFK) |
| 🚫 | **Bans** | For 10 min up to forever, by **IP**, **ID** (the identity key), **MAC** (the PC's network card, sent as a fingerprint) or everything; an IP or MAC ban holds every profile on that PC. Listed and lifted in Server settings |
| 🌗 | **Themes** | Light (soft grey), Dark, Midnight (almost black), **SPEAK2MUCH** (the logo's colours, a warm gradient with a fine grain and the monkey, big and faint, behind everything) and **Baby Lady** (soft pinks) |
| 🌍 | **Languages** | English and Portuguese built in — add a language with a single JSON file |
| 🔄 | **Auto-update** | Checks GitHub Releases on start and updates in one click, without running the app as administrator (it swaps its own exe; older installs ask Windows once) |
| 💬 | **Chat with friends anywhere** | Click a friend: *Send message*, *Join their server*, *Poke*. Messages open in pop-up chats at the bottom right — also private messages from people in your server |
| 📱 | **Android** | The same app on your phone: rooms and chat as pages, big buttons, a hold-to-talk button, voice that keeps going with the screen off — see [Android app](#-android-app) |
| 🪶 | **Lightweight** | ~10 MB client, a few MB of RAM on the server |

## 📣 Announcements and forums

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/announcement-editor.png" alt="Announcement editor"><br><sub><b>Announcement editor</b> — formatting bar, room picker, cover picture, colour, pin and notify, with a live preview.</sub></td>
    <td width="50%"><img src="docs/screenshots/announcements.png" alt="An announcement"><br><sub><b>What readers see</b> — pinned on top; the spoiler opens on click, the room card joins the voice room, <code>@Carla</code> is highlighted for Carla.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/post-editor.png" alt="Forum post editor"><br><sub><b>Forum post editor</b> — the same editor, plus the forum's tags.</sub></td>
    <td width="50%"><img src="docs/screenshots/forum-settings.png" alt="Forum settings"><br><sub><b>Forum settings</b> — guidelines, tags with colours, order of posts, who may post and who may reply.</sub></td>
  </tr>
</table>

### Announcement rooms

Everyone reads; posting is for groups with **Post announcements** and for the groups you tick in the room's settings.

- **New announcement** (button at the bottom of the room) opens the editor:
  - **Write** — an optional title and the text, with the [formatting bar](#formatting) and a live preview.
  - **Pictures and colour** — a cover picture on top, up to 8 more pictures under the text (click one to see it big), and the colour of the card's edge. A post with only a cover and no text becomes a **section banner**.
  - **Publish** — *Pin to the top of the room*, and *Notify everyone who can see this room* (a pop-up and a sound for everyone online, even if they are elsewhere).
- Right-click a card: react, **Edit announcement**, **Pin / Unpin**, copy the text, delete. Edited cards say "(edited)".
- Room settings → **Announcements** tab: a **pinned note** shown above the cards, **who can post** (groups), and whether readers can **react**.

### Forum rooms

- **New post** opens the same editor with a title (required), text, cover, pictures, colour and the forum's **tags**.
- The forum shows the guidelines, filters by tag, a search box, and posts in the order you chose. Pinned posts stay on top; closed posts show a lock.
- Open a post to read it and the replies. Replies have the formatting bar too (Ctrl+Enter sends).
- The author can **edit** and **delete** a post; moderators can also **pin**, **close** (no more replies) and **reopen** it, and delete any reply. Right-click a post in the list for the same actions.
- Room settings → **Forum** tab: **guidelines** (formatted), **tags** with emoji and colour (or one click on the ready-made ones), *a post needs at least one tag*, **order** (latest activity, newest, most replies), **who can start posts** and **who can reply** (groups; none ticked = everyone).

### Rules to enter

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/rules-gate.png" alt="A newcomer"><br><sub><b>A newcomer</b> — every room is blurred and locked; the rules room opens by itself with the accept button. Room links in the rules show a lock too.</sub></td>
    <td width="50%"><img src="docs/screenshots/rules-settings.png" alt="Rules to enter settings"><br><sub><b>Server settings → Rules to enter</b> — the rules room, the group people get, hidden or blurred, the button's text.</sub></td>
  </tr>
</table>

Like a membership screen: someone new has to read the rules and accept them before they see the server.

1. Create an announcement room (for example *rules*) and post the rules in it.
2. Click the server name → **Rules to enter…**, turn it on, pick the rules room, the group people get when they accept (USER, or one of your own groups that can see the rooms), and how the other rooms look until then:
   - **Hidden** — only the lobby and the rules room are there;
   - **Blurred and locked** — every room is there with its name blurred and a lock; clicking one says *Accept the rules to see this room*.
3. Someone new joins: they are put in the built-in **NEWCOMER** group (no permissions, a green *NEW* badge next to their name), the rules room opens by itself, and they can't chat, join rooms or open other rooms.
4. They click the button (*I accept the rules*, or your own text): NEWCOMER goes, the group you chose comes, and the whole server appears.

People who were already members when you turned it on are not asked. Admins can still move someone in or out of NEWCOMER by hand in **Members**.

### Formatting

The bar above the text box (in the post editor and in forum replies) does all of this; you can also type the marks yourself, in chat messages too.

| Type | Shows |
|---|---|
| `**bold**`, `*italic*`, `__underline__`, `~~strike~~` | **bold**, *italic*, underline, ~~strike~~ |
| `` `code` `` and three backticks on their own lines | code, code block |
| `\|\|secret\|\|` | a spoiler, hidden until clicked |
| `# Title`, `## Title`, `### Title` | three sizes of titles |
| `- item`, `1. item`, `> quote`, `---` | lists, numbered lists, quotes, a divider |
| `https://…` or `[text](https://…)` | a link (the server can add a preview) |
| `[[https://…\|Open the site]]` | a link **button** |
| `<#12>` or `#room-name` | a **room link**: click it to open a text, announcement, forum or file room, or to **join** a voice room. Rooms you can't see show as "🔒 No access" |
| `[text](#12)` | a room link with your own text |
| `[[#12\|Join us]]` | a **room card** with the room's banner, who is in it and a Join/Open button |
| `@name` | a mention, highlighted for that person |

You never need to know room numbers: the **#** button on the bar lists the rooms (tick *As a card* for a room card), **@** lists the people online, and **?** shows this list. Ctrl+B, Ctrl+I and Ctrl+U work while typing.

## 👋 Friends without a central server

SPEAK2MUCH has no accounts and no central server, and friends work without one too:

- **Everyone has a friend ID**, like `#12345678`, shown at the top of the friends panel (click to copy). It is worked out from your identity (the key the app made on first launch), so no server hands it out and it never changes.
- **Friendship goes both ways.** Adding someone — by typing their ID, or from their profile card in a server — sends them a **friend request**. They see it on their home screen (and on your card) with *Accept* / *Decline*; once they accept, you are friends on both sides. Removing a friend removes you from their list too.
- **Requests and messages travel through a server your friend is on.** If they're in the server you're in, it goes through it. If they're on another server from your list, the app opens a light, invisible link to that server (no room, not listed, not counted as online) just to pass the message; the friend answers the same way. A request waits on your PC until your friend shows up on one of your servers. Servers hand messages over and forget them — nothing is stored.
- **Your friends list stays on your PC.** Nobody else knows who your friends are.
- **Where they are comes from the servers in your list.** Every server already answers the public query that fills your server cards (players, ping). It now also lists who is online there: a short piece of their identity (the part the friend ID comes from), their name, the game they are playing, and their room if that room is public. Your home screen asks the servers you bookmarked and shows the friends it finds.
- **Each side chooses.** In **Options → Privacy → Game and friends** you can stop sharing your game and leave the public list (you still show inside the server as usual). A server admin can turn the list off for the whole server with `S2M_PUBLIC_PRESENCE=false`.

So you see a friend when they are on one of *your* servers. Someone added by ID shows as `#12345678` until they are seen for the first time; then their name fills in. Nothing is stored anywhere except on the PCs and the servers you already use.

## 🔒 Security

- **Everything is encrypted.** Logins, chat, private messages, files and control messages travel over a [Noise](https://noiseprotocol.org/) `XX` channel (X25519, ChaCha20-Poly1305, BLAKE2s). Voice and live streams are sealed with ChaCha20-Poly1305 using keys handed out over that channel; replayed or forged packets are dropped. Only the public server card (name, players, ping) is sent in the clear.
- **People have an identity nobody can copy.** Your app keeps a secret that never leaves your PC; it turns it into a key and proves it while connecting. What servers and other people see is only a fingerprint of that key, so nobody can pretend to be you (or an admin) even with a modified app. Servers from before 0.17 convert their members, bans and history automatically on the first start.
- **Servers have an identity.** Each server makes a long-term key on first start (`server_key` in its data folder; a backup server copies it). Your app remembers it per server and, if it ever changes, stops and asks before connecting — it shows the new key's fingerprint, which the server also prints in its log at start.
- **Abuse limits.** At most `S2M_MAX_PER_IP` connections per address (default 10), 30 new connections per address per minute, and five wrong passwords (server or admin) within ten minutes lock that address out for ten minutes.
- **Signed installer.** The build is ready for [SignPath](https://signpath.org/) (free for open-source projects): add the repository variable `SIGNPATH_ORGANIZATION_ID` and the secret `SIGNPATH_API_TOKEN` (optionally `SIGNPATH_PROJECT_SLUG` and `SIGNPATH_POLICY_SLUG`) and every release's app and installer are signed.

## 🤖 Bots

### Build bots in the web panel (no code)

In the panel, **+ New bot**: a name, a starting point (empty, *Welcome + rules*, *Game news*, *Commands*, *Scheduled message*, *DJ (music)*, or *Python code*), the server it joins and its group. The panel makes the bot account and its token by itself and runs the bot — no program, container or token to copy.

Then draw what it does in the **flow editor**: drag boxes from the left, pull a line from a box's right dot to the next box, click a box to change it.

| Triggers | Conditions | Actions |
|---|---|---|
| someone joins the server / leaves / enters a room · a chat command (`!hello`) · a message containing… · every X minutes · every day at HH:MM · when the bot starts | first visit? · in a group? · in a room? · text contains? · compare two values · chance (%) | send a message (same place, private, server chat, a room) · post in a room (announcement cards in announcement rooms) · set its status · go to a room · poke the person · wait · set a variable (kept between runs, can count) · pick at random · get from a website (JSON) · **news** (Steam patch notes, Google News on any words, any RSS feed) · write in the log |

Texts can use `{user}`, `{room}`, `{text}`, `{args}` (what follows the command), `{first}`, `{online}`, `{groups}`, `{title}` `{summary}` `{link}` (news) and your own variables. Each bot has a **Log** (what it did and why not), a picture from an image link, a status text, and **Turn on / Turn off**. The server needs a *Bot port* (servers made in the panel have one).

**Logic.** The *Logic* boxes make real programs without code:

| Box | What it does |
|---|---|
| **If** | yes / no from a condition: `{args.count} >= 2 and {user} != "Bob"`. Compare with `= != > < >= <=`, `contains`, `startswith`, `endswith`, `in` (`{args[0]} in rock,paper`); join with `and` / `or`, flip with `not`, group with `( )` |
| **Switch** | one exit per case (one per line, `rock, pedra` for several values, `sci*` for "starts with") and a *default* |
| **For each** | runs its *each* exit once per item of a list (`{item}`, `{index}`, `{number}`, `{count}`), then *done* |
| **Repeat N times** | the same, N times (at most 200) |
| **Calculate** | `({score} + 5) * 2`, `round()`, `floor()`, `ceil()`, `abs()`; text + text joins them |
| **List** | add, add if not there, remove, remove by position, set from text, empty, shuffle, sort, reverse, pick one at random; kept between runs unless *Forget after this run* |
| **Text tools** | upper/lower case, capital first, trim, length, count words, replace, split, join, first N characters, keep only the number |
| **Stop here** | ends that branch |

Lists and fields work everywhere: `{args[0]}` is the first word after a command, `{args[1]}` the second, `{args[-1]}` the last, `{args.count}` how many, `{args.rest}` everything after the first; `{queue[0]}`, `{queue.count}` for your lists; `{result.price}` for a field of JSON from a website. Values made during a run (Set, Calculate, List) are shared by all its branches, so a total adds up across a *For each*.

More triggers: a private message to the bot, the bot mentioned, any chat message, someone leaves a room, starts a game (`{game}`), starts a stream. More conditions: **has a permission?** (the person's real permissions from their server groups: kick, ban, move, manage rooms…), **group power at least?**, **in the bot's room?**, **not used recently?** (a cooldown, per person or for everyone; `{wait}` seconds to go), **between hours?** and **is someone online?**. More actions: move the person, kick them (from the server or the room), react to the message, delete the message (for filters).

**Who can use a bot.** In a bot's **Settings**: *Everyone*, *Only these groups* (tick them) or *Nobody* (it only acts on its own: joins, timers, news). Someone who may not use it is ignored, or gets your answer in private. Each command box can choose otherwise (*everyone* or *only these groups*), e.g. a DJ for staff whose `!np` is open to all. Code bots get the same choice as `BOT_CONTROL`. The *DJ* starting point is for SUPERADMIN and ADMIN, with `!np` open and `!play` only from the music room; *Commands* has a 10-second cooldown on the dice.

**Music.** The *Music* boxes play into the bot's voice room: **Play music** (replaces the queue), **Add to the queue**, **Next song**, **Stop the music**, **Volume** (`30`, `+10`, `-10`), **Repeat the queue** and **Playing?**. A source can be a YouTube video or playlist, SoundCloud, a radio stream (`https://…/stream.mp3`, Icecast, `.m3u8`), or plain words to search YouTube; left empty it takes what came after the command (`!play lofi radio`). The *DJ* starting point has `!play`, `!queue`, `!skip`, `!stop`, `!vol` and `!np` ready; pick its voice room in the *Go to a room* box. The Docker image has ffmpeg and yt-dlp (with deno, which YouTube needs), and keeps yt-dlp up to date once a day (`S2M_MUSIC_UPDATE=0` turns that off). If YouTube asks to *confirm you're not a bot* (it happens to some server addresses), export your YouTube cookies to a file in the volume and set `S2M_YTDLP_COOKIES` to its path, e.g. `/data/cookies.txt`. When a song can't play, the bot's Log says why. A box bot's **Music** tab in the panel is a player: what's playing with a timeline you can click to jump, play/pause, stop, next, volume and repeat; the queue (play now, reorder, remove); and **saved lists** you can make, edit, play or add to the queue, or save the queue as one (any music bot of the panel can use them).

**Python code** *(panel owners only)*. Pick *Python code* and write the bot in the panel's editor, starting from an example. `s2m.py` (see [Bots as programs](#bots-as-programs)) sits next to your code: `from s2m import Bot`. Under **Libraries**, list any pip packages, one per line like `requirements.txt`; they install into the bot's own environment when you save. Or give a **GitHub link**: the panel clones the project, installs its `requirements.txt` and runs the file you name; **Get the latest** pulls it again. Whatever the code prints shows in the Log, and the panel starts it again if it stops. Each code bot lives in `/data/bots/<id>`.

**Export and import.** **Export** saves every bot of a server to a file (flows or code, pictures and the bots' keys: keep it private). **Import** loads it into a server; bots with the same name are replaced. Imported onto a **backup server**, the bots keep their accounts and are set to *Only while the main server is down*: the panel checks the main server every few seconds, starts them when it stops answering and stops them when it comes back, so a bot never shows up twice.

### Bots as programs


Bots are programs that join your server like a person: a music bot in a voice room, game news posted in a room, a welcome message for newcomers, a `!roll` command — whatever you write.

1. In the app: **server menu → Bots… → Create bot**. Pick its name and group (it can do what that group allows, like anyone else). Copy the **token** — it's shown once.
2. Start the bot program with the token. It connects to the **bot API**, a WebSocket on `S2M_BOT_PORT` (each server's *Bot port* in the panel).
3. It shows in the user list with a **BOT** tag. *New token* or *Remove* in the same window cut it off at once; both are in the audit log.

**The API in one paragraph.** Send `{"token": "s2mbot_…"}` first. After that every server message arrives as JSON — the same messages the app gets, starting with `Welcome` (rooms, people, your id) — and you send app messages as JSON, e.g. `{"Chat": {"scope": {"Channel": 3}, "text": "hi", "image": null}}`, `{"JoinChannel": {"channel_id": 5, "password": ""}}` or `{"SetStatus": {"text": "!help"}}`. **Binary** frames are sound: one Opus packet each (48 kHz, mono, 20 ms, at most ~60 a second), heard by everyone in the bot's room. Logins, other bots' accounts and lives are off limits; mistakes come back as `{"error": "…"}`.

Every example bot answers `!help` with all it can do, can be limited to some groups (`!control`), and gets its status and picture from the chat (`!status`, `!avatar <image link>`).

**Ready-made examples** in [`examples/bots`](examples/bots) (Python, `pip install websockets`):

| Bot | What it does |
|---|---|
| `welcome_bot.py` | Private welcome to everyone who joins, the rules to first-timers (your own texts, any language); `!rules`, `!ping`, `!roll`, `!who` |
| `music_bot.py` | DJ: a playlist in a loop in a voice room (e.g. the lobby), run from the chat: `!play`/`!add` (songs or YouTube playlists), `!list`, `!start`, `!stop`, `!skip`, `!volume` (at once), `!loop`, `!shuffle` |
| `news_bot.py` | News in the rooms you pick: Steam patch notes (`steam:730`), Google News on any topic (`news:tech stocks`), any RSS feed; set up with `!feed add <room> \| <source>` |
| `game_news_bot.py` | The older one-room version of the news bot (Steam only) |

```bash
cd examples/bots
S2M_BOT_URL=ws://127.0.0.1:9988 S2M_BOT_TOKEN=s2mbot_... python music_bot.py
# or in Docker, next to the server on the same network:
docker run -d --network <your-network> -e S2M_BOT_URL=ws://speak2much:9988 -e S2M_BOT_TOKEN=s2mbot_... \
  ghcr.io/nunesdanielpt/speak2much-bots music_bot.py
```

The bot API is plain WebSocket: keep it on your machine or Docker network (as the compose file does), or put it behind an HTTPS reverse proxy (`wss://`) for bots running elsewhere. Wrong tokens count towards the abuse limits.

## 🧠 How it works

### Overview

```mermaid
flowchart LR
    subgraph PC_A["🖥️ Alex's PC (Windows)"]
        A[SPEAK2MUCH]
    end
    subgraph PC_B["🖥️ Sam's PC (Windows)"]
        B[SPEAK2MUCH]
    end
    subgraph SRV["🐳 Linux server (Docker)"]
        S[speak2much-server<br/>one port, TCP + UDP]
    end

    A -- "TCP · channels, chat, signalling" --> S
    B -- "TCP · channels, chat, signalling" --> S
    A <-- "UDP · Opus voice" --> S
    B <-- "UDP · Opus voice" --> S
    A <== "direct UDP · H.264 video + audio<br/>(P2P, not through the server)" ==> B

    style S fill:#7C5CFF,color:#fff,stroke:#7C5CFF
    style A fill:#1B1D2B,color:#fff,stroke:#22D3EE
    style B fill:#1B1D2B,color:#fff,stroke:#22D3EE
```

- **Control (TCP)** — joining, switching channels, chat, pokes, who is streaming.
- **Voice (UDP)** — the server forwards voice packets only to people in the same channel.
- **Stream (P2P UDP)** — the server only introduces the two PCs. After that they talk directly.

### How a P2P connection is made (hole punching)

```mermaid
sequenceDiagram
    autonumber
    participant S1 as Sam (streams)
    participant SV as Server
    participant A1 as Alex (watches)

    S1->>SV: UDP "hello" from the P2P socket
    A1->>SV: UDP "hello" from the P2P socket
    Note over SV: learns each public IP:port<br/>(as their NAT shows it)
    S1->>SV: StreamStart (Screen 1, 1080p, 30 fps)
    SV-->>A1: Sam is LIVE
    A1->>SV: StreamWatch(Sam)
    SV-->>S1: StreamPeer(Alex, public + LAN address, session)
    SV-->>A1: StreamPeer(Sam, public + LAN address, session)
    par both sides punch the NAT at the same time
        S1->>A1: punch
        A1->>S1: punch
    end
    Note over S1,A1: NAT open ✔ direct connection<br/>no answer after 3 s → packets go through the server instead
    S1-)A1: H.264 video in UDP fragments
    S1-)A1: stereo Opus audio
    A1-)S1: asks for a keyframe on packet loss
```

### Your voice, end to end

```mermaid
flowchart LR
    M[🎤 Microphone] --> RS[Resample<br/>48 kHz]
    RS --> NN[RNNoise<br/>removes noise]
    NN --> AG[Automatic<br/>gain]
    AG --> G{PTT / VAD}
    G -- talking --> OP[Opus<br/>20 ms]
    G -- quiet --> X((silence))
    OP --> U[UDP ➜ server]
    U --> J[Jitter buffer<br/>per person]
    J --> MX[Stereo mix]
    MX --> H[🎧 Headphones]

    style NN fill:#22D3EE,color:#000
    style OP fill:#7C5CFF,color:#fff
```

### Your screen, end to end

```mermaid
flowchart LR
    C[Capture<br/>screen or window] --> Y[RGBA ➜ I420<br/>+ resize]
    Y --> E[OpenH264<br/>fixed bitrate]
    E --> F[1150-byte<br/>fragments]
    F -->|P2P UDP| AS[Reassembly<br/>per frame]
    AS --> DE[H.264<br/>decode]
    DE --> T[GPU texture<br/>stage / fullscreen]
    AS -. lost packets .-> K[request keyframe]
    K -.-> E
```

### Automatic updates

```mermaid
flowchart LR
    O[App starts] --> Q{GitHub:<br/>newer release?}
    Q -- no --> OK[carry on]
    Q -- yes --> P[Prompt: update now?]
    P --> DL[Download the installer]
    DL --> I[Silent install]
    I --> RE[Reopens updated ✔]
```

> To ship a release, bump `version` in `Cargo.toml` and push to `main`. CI builds the installer, creates release `vX.Y.Z`, and every client built by CI is notified on its next start.

---

## 🐳 Run a server in 2 minutes

You install **one container with a web panel**; in the panel you create your servers (one or several), start and stop them, change every setting and build bots. Nothing to compile: it runs the published image.

### With Portainer (from zero)

1. **Stacks → Add stack**, give it a name (e.g. `speak2much`).
2. Build method **Repository**: URL `https://github.com/NunesDanielPT/SPEAK2MUCH`, compose path `docker-compose.yml`.
3. *Environment variables* (optional): `S2M_PANEL_PASSWORD` (otherwise you choose it on the first visit), `S2M_PANEL_PORT` if 8080 is taken. To join a Docker network you already have (your reverse proxy's), use the *Web editor* instead, paste `docker-compose.yml` and remove the `#` from the four `networks:` lines at the end (no space before `networks:`).
4. **Deploy the stack**.
5. Open `http://<your machine>:8080`. No password set? Open the container's **Logs**: a *setup code* is printed there; type it in the page with the password you want.
6. **+ New server**, pick a name, **Create**: it starts at once. The *Connect* tab says which ports to forward on your router and what people type in the app.
7. In the app: *Add server* → `your-address:9987` → click the server's name → *Use privilege key* with the key from the panel's **New privilege key**: you are the owner.

To update: *Pull and redeploy* with **Re-pull image** on.

### With Docker Compose

```bash
git clone https://github.com/NunesDanielPT/SPEAK2MUCH
cd SPEAK2MUCH
cp .env.example .env      # optional: password, ports
docker compose up -d
docker compose logs       # the setup code, the first time
```

### Ports

| Port | Protocol | What for |
|---|---|---|
| 8080 | TCP | the panel — put it behind HTTPS (e.g. Nginx Proxy Manager) if you open it to the internet |
| 9987–9996 | TCP + UDP | your servers: forward the ports of the servers you create (the panel's *Connect* tab lists them) |

### One server without the panel

`docker-compose.single.yml` runs a single server set only by environment variables — handy for a second machine that is just a [backup server](#backup-server-automatic-failover). In Portainer use that compose path instead. Building the image yourself (developers): `docker compose -f docker-compose.yml -f docker-compose.build.yml up -d --build`.

The single server (`docker-compose.single.yml`) — and every server the panel starts, under its *Settings* — uses these settings:

| Variable | Default | Purpose |
|---|---|---|
| `S2M_IMAGE` | `ghcr.io/nunesdanielpt/speak2much-server:latest` | Image to run; pin a version such as `:0.8.1` if you prefer |
| `S2M_PORT` | `9987` | Port for TCP **and** UDP |
| `S2M_NAME` | `SPEAK2MUCH Server` | Server name |
| `S2M_WELCOME` | `Welcome to SPEAK2MUCH!` | Welcome message |
| `S2M_PASSWORD` | *(empty)* | Password needed to join |
| `S2M_ADMIN_PASSWORD` | *(empty)* | Optional: logging in with it gives SUPERADMIN for that session. The privilege key below is the usual way |
| `S2M_MAX_CLIENTS` | `64` | Maximum number of connected people |
| `S2M_DATA` | `/data` | Where permanent rooms, the logo and the banner are stored |
| `S2M_DESCRIPTION` | `A SPEAK2MUCH community server.` | Text on the server card |
| `S2M_TAGS` | *(empty)* | Comma-separated tags on the server card, e.g. `EN,Gaming,CS2` |
| `S2M_LOGO` | `<data>/logo.*` | Server logo (PNG/JPEG/WebP, ≤ 1 MB) |
| `S2M_BANNER` | `<data>/banner.*` | Server banner, animated GIF or WebP (≤ 3 MB) |
| `S2M_RELAY` | `true` | Forward lives through the server when a direct connection fails (also switchable in the app) |
| `S2M_RELAY_MAX_KBPS` | `4000` | Most a single live may use through the relay |
| `S2M_LINK_PREVIEWS` | `true` | Make previews for links posted in chat (public addresses only) |
| `S2M_PUBLIC_ADDRESS` | *(empty)* | Your public address, e.g. `voice.example.com:9987`: invite links use it, and the `{ip}` spacer variable shows it |
| `S2M_MAX_FILE_MB` | `200` | Biggest file one can upload to a file room |
| `S2M_FILES_QUOTA_GB` | `10` | Space for all file rooms together (kept in `/data/files`) |
| `S2M_MIRROR_KEY` | *(empty)* | Shared secret between a main server and its backup (see [Backup server](#backup-server-automatic-failover)) |
| `S2M_MIRROR_OF` | *(empty)* | On a backup: the main server's address (`host:port`) |
| `S2M_MAX_PER_IP` | `10` | Most connections at once from one address (0 = no limit) |
| `S2M_BACKUP_HOURS` | `24` | Zip the data folder every N hours (0 = only with *Back up now*) — see [Backups](#backups) |
| `S2M_BACKUP_KEEP` | `7` | How many backups to keep |
| `S2M_BACKUP_DIR` | `<data>/backups` | Where backups go (point it at another disk if you can) |
| `S2M_BACKUP_FILES` | `true` | Include the file rooms' files (they can be big) |
| `S2M_BOT_PORT` | *(off; port + 1 for servers made in the panel)* | Port of the [bot API](#-bots) (WebSocket) |
| `S2M_BOT_BIND` | `0.0.0.0` | Address the bot API listens on |
| `S2M_PUBLIC_PRESENCE` | `true` | List who is online (name, game, public room) in the public query, so friends see each other on their home screens |
| `S2M_NETWORK` | *(unset)* | Optional existing Docker network to join (see the compose files) |

**Router:** forward **TCP and UDP** on `S2M_PORT` to the server if people connect from outside your network.

### Become the first SUPERADMIN

On its first start the server writes a one-time **privilege key** in its log:

```
No SUPERADMIN yet. Privilege key (use once in the app:
click the server name > Use privilege key):
    ABCDE-FGHJK-LMNPQ-RSTUV
```

Connect with the app, click the server name at the top left, choose **Use privilege key…** and paste it. From then on that PC is SUPERADMIN: click the server name for **Server settings**, **Groups and permissions**, **Members** and **Bans**, and right-click rooms and people for everything else. Groups, members, bans, chat history and forums live in the `/data` volume.

Whoever uses a privilege key becomes the server's **owner**: SUPERADMIN, and above every other SUPERADMIN — only the owner can take SUPERADMIN away from someone, and nobody can kick, ban or regroup the owner. Giving someone SUPERADMIN asks *Are you sure?* first.

Lost the key, or gave SUPERADMIN to the wrong person? Make a new one from the server's console (it works while the server runs):

```bash
docker exec speak2much-server speak2much-server privilege-key
```

It prints a fresh one-time key; use it in the app the same way and you are the owner.

### Backup server (automatic failover)

Run a second server on another machine and it takes over by itself when the main one goes down — people stay in their rooms.

| Variable | Where | Purpose |
|---|---|---|
| `S2M_MIRROR_KEY` | main **and** backup | The same secret on both; a backup with another key is refused |
| `S2M_MIRROR_OF` | backup only | The main server's address, e.g. `192.168.1.10:9987` |
| `S2M_MIRROR_BACKUP` | main only | The backup's address as people reach it, e.g. `backup.example.com:9987`. **Only that machine may link as the backup** (anyone else is refused and counted like a wrong password), and the main server passes the address to every app, which tries it when the main server doesn't answer |

How it behaves:

1. **In step:** the backup links to the main server and copies its data folder (rooms, groups, members, bans, rules, chat history, pictures, file rooms), checking for changes every 2 seconds.
2. **On standby:** while the main server is up the backup serves nobody; anyone who reaches it is told to move on and their app quietly tries the same address again.
3. **Takeover:** about 3 seconds after the main server stops answering, the backup loads the copied data and starts serving. Apps reconnect by themselves to the same room; only then does a pop-up say *You were redirected to the backup server*.
4. **Handback:** when the main server comes back, the backup first sends it everything that changed meanwhile, then steps back. Apps return to the main server without a word.

**How people reach the backup:** the main server names it (`S2M_MIRROR_BACKUP`) and every app that connects learns that address and keeps it, without anyone seeing it. When the main server stops answering, the backup takes over in about 3 seconds and the apps go there on their own (while the main one is up the backup answers *standby*, so trying it costs nothing). The backup can be on another network, address or port. Other ways, if you prefer **one address that can lead to either machine**:
- a **domain name with both IPs** (two `A` records, e.g. at Cloudflare or DuckDNS) — the app tries every address behind the name and skips one on standby; or
- a **virtual IP** shared by the two machines (keepalived) with the router forwarding the port to it.

Both servers must run the same SPEAK2MUCH version.

**With the web panel** it is three fields. On the main server's **Overview**, *Backup server > Set up a backup* asks for the backup machine's address and port, makes the key and shows what to copy. On the backup machine's panel, **New server > Backup**: paste the key, the main server's address, and pick a port. The backup copies everything, including the server's passwords, and is named after the main one with `_backup`. For its bots, see *Export and import* in [Bots](#-bots).

### Backups

Every 24 hours (`S2M_BACKUP_HOURS`) the server zips its whole data folder — rooms, groups, members, bans, chats, forums, pictures and file rooms — into `backups/` inside it, keeping the newest 7 (`S2M_BACKUP_KEEP`). People with the *audit log and backups* permission can also click **Back up now** in **Server settings → Audit log**.

To restore: stop the server, empty the data folder (keep `backups/`), unzip the backup you want into it, start the server.

### Invite links

**Server settings → Invite links** (or *Invite people…* in the server menu) makes links like `speak2much://join/voice.example.com:9987/Ab3dEfGh2k`: valid for an hour, a day, a week or forever, for 1, 5, 25 or any number of people, optionally starting in a room and giving a group. Clicking one in a browser, Discord or the chat opens SPEAK2MUCH, asks *Join this server?*, adds it to the list and lets the person in **even if the server has a password** — and from then on they come back without it. Set `S2M_PUBLIC_ADDRESS` so links carry your public address. Every link made, removed or used is in the audit log.

### Demo server in one command

Want to show what SPEAK2MUCH can do, or just see it all at once? Run this once next to the running server:

```bash
docker exec speak2much speak2much-server seed-demo
# options: --gate (new people accept the rules first), --name "My Demo",
#          --network <docker network> (written into the bots file)
```

In a few seconds it builds, the way an admin would in the app:

- **Groups** VIP, Streamer, Gamer and Bot with icons and name colours (and icons for the built-in groups)
- **Rooms of every kind** with banners: announcements, rules, a text chat, a game news room, a forum with tags, a file room, voice rooms (push-to-talk only, password, slots, sub-rooms, AFK), a staff-only room and spacers with live variables and rotating text
- **Content**: announcement cards with pictures and a download button, a chat with links, mentions, room chips, spoilers, a picture, reactions and a pinned message, forum posts with replies (one pinned and closed), files to download, a server banner, logo, description and welcome message
- Five **demo people** (Ana, Leo, Maya, Kai, Nina) with photos, statuses, games and groups, who write and react
- An **invite link** that never runs out (printed at the end)
- Three **bot accounts** (Welcome Bot, DJ Monkey, Game News): their tokens go into `demo-bots.yml` in the data folder, a ready Compose stack using `ghcr.io/nunesdanielpt/speak2much-bots`

Rooms that already exist with the same name are left alone. It logs in with a token the server writes into its data folder at every start (`local-admin-token`), so only someone with access to the server's files can run it. It runs once; `--again` adds it once more, and `--banners` only draws the demo rooms' banners again (after an update).

### Audit log

**Server settings → Audit log** lists who did what, newest first: kicks, bans and lifted bans, moves, rooms created, changed or deleted, chats cleared, other people's messages deleted, groups given or edited, server settings, invite links and backups. Only groups with the *See the audit log and make backups* permission see it (ADMIN and SUPERADMIN by default). The last 2000 entries are kept.

## 🖥️ Web panel (several servers in one container)

The same image can run a **web panel** instead of a single server: a page with a password where you create servers, start and stop them, watch their console and change every setting — several servers in one container.

It is what `docker-compose.yml` runs (see [Run a server in 2 minutes](#-run-a-server-in-2-minutes)).

Open `http://<your machine>:8080` (better behind your HTTPS reverse proxy). The first time, choose a user name and password with the **setup code** printed in the container's log — or set `S2M_PANEL_PASSWORD` (user `admin`, or `S2M_PANEL_USER`).

**Users.** The owner can add people under **Users**. An **owner** does everything. An **admin** sees and runs only the servers ticked for them, with those servers' bots (start, stop, console, settings, backups, privilege keys, flow bots); admins can't create or delete servers, manage users or touch code bots. Panels from before users existed keep their password as the owner `admin`.

What the panel does, per server:

- **Overview**: state, uptime, port, the address to share, **new privilege key**, **back up now**.
- **Console**: the live log, follow the end, copy.
- **Settings**, in plain words: name, ports, passwords, max people, start with the panel, the server card (welcome, description, tags, public address), files and link previews, lives relay, connections per address, automatic backups, the backup server (mirror), and any other `S2M_*` setting.
- **Backups**: the list, download, back up now.
- **Connect**: the ports to publish and forward, and the address people type.
- **New server** picks free ports in the published range; **Delete** keeps or removes its folder.

Every server lives in `/data/servers/<name>`. A volume that already holds a server (an older one-server setup, or `docker-compose.single.yml`) shows up as **Main** with all its rooms, people and files — switching an existing stack to the panel is just changing the compose file (keep the same stack name, so the volume stays). Its settings (mirror, passwords, card) are then set in the panel.

| Setting | Default | |
|---|---|---|
| `S2M_PANEL_PORT` | `8080` | the panel's port |
| `S2M_PANEL_PASSWORD` | *(empty)* | the owner's password (otherwise chosen on the first visit) |
| `S2M_PANEL_USER` | `admin` | the owner that `S2M_PANEL_PASSWORD` sets |
| `S2M_PANEL_PORTS` | `9987-9996` | ports servers may use — publish the same range, TCP and UDP |

## 🪟 Run a server on Windows

No Docker needed: download **`SPEAK2MUCH-Server-Setup-<version>.exe`** from the [latest release](../../releases/latest) and install it. It installs the server and a window to run it:

- **Several servers on one PC**, each with its own port, passwords and folder (`%LOCALAPPDATA%\SPEAK2MUCH Server\<name>`). *New server* picks a free port for you.
- **Start, Stop, Restart**, and a **Console** with the server's log (copy it, follow the end).
- **New privilege key** (become the owner) and **Open its folder** (rooms, people, chats, files, backups).
- **Settings**: name, port, bot port, admin password, server password, max people, and any other `S2M_*` setting from the Docker section, one `KEY=value` per line.
- **Ports and connecting**: the ports to open, a button for the Windows Firewall, router port forwarding, and the addresses people type.
- **Open with Windows** (minimised), and servers that start when the window opens. Closing the window stops its servers (or minimise instead).

Ports, per server:

| Port | Protocol | What for |
|---|---|---|
| 9987 (its port) | TCP | the app connects here — required |
| 9987 (its port) | UDP | voice — required |
| 9988 (its bot port) | TCP | bots on other machines — optional |

The installer allows the server through the Windows Firewall (one rule covers every server). For people outside your home, forward the TCP and UDP port on your router to this PC.

## 🖥️ Windows client

1. Download `SPEAK2MUCH-Setup-x.y.z.exe` from the [latest release](../../releases/latest).
2. Install it and keep **"Allow through the firewall"** ticked (that's what lets P2P work).
3. The first launch walks you through theme, language, nickname and microphone.
4. **Add server** → address and port, then **Connect**.
5. Set your push-to-talk key in **Options → Hotkeys**.

## 📱 Android app

The Android app is **paused**: no new APKs are built or released for now. Its code stays in `android/`.

## ❓ FAQ

<details>
<summary><b>What if a direct connection isn't possible?</b></summary>

Direct P2P needs at least one side behind a "regular" NAT (most home routers). When both are behind **symmetric NAT or CGNAT**, or one player is on the same LAN as the server, the direct path can fail. After 3 seconds without a direct answer the client switches to the **server relay** and the stage shows "through the server". If the server admin set `S2M_RELAY=false`, the live can't start in that case.
</details>

<details>
<summary><b>Windows says "Windows protected your PC" when I install.</b></summary>

That is Microsoft SmartScreen: the installer is not code-signed yet, so Windows doesn't know the publisher. Click **More info → Run anyway**. Signing is on the roadmap. Builds are made by GitHub Actions from this repository, so you can always check what you install.
</details>

<details>
<summary><b>Is the firewall set up correctly?</b></summary>

The installer removes any old rule for SPEAK2MUCH (including the "block" rules Windows creates if someone clicks **Cancel** on its prompt) and adds one inbound "allow" rule for all network types. You can check it any time in **Options → System → Windows Firewall**, and fix it there with one click.
</details>

<details>
<summary><b>How much upload does streaming use?</b></summary>

The chosen bitrate **per viewer**. 1080p at 5000 kbps with 3 viewers ≈ 15 Mbps of upload.
</details>

<details>
<summary><b>A game window shows up black.</b></summary>

Some games in exclusive fullscreen can't be captured as a window — share the **screen** instead.
</details>

<details>
<summary><b>Is voice encrypted?</b></summary>

Not yet. Use it on a trusted network or over a VPN. ChaCha20 with a key negotiated at connection time is planned.
</details>

<details>
<summary><b>Can I translate the app?</b></summary>

Yes — copy `client/locales/pt.json`, translate the values and add one line to `client/src/i18n.rs`. See [CONTRIBUTING.md](CONTRIBUTING.md).
</details>

## 🗺️ Roadmap

- [ ] **Windows server** — run the server natively on Windows, with its own installer (no Docker needed)
- [x] **Android app** — join servers, talk, chat and watch lives from your phone
- [x] Groups and permissions, custom groups with icons, bans, privilege key
- [x] Rooms visible only to selected groups, room banners
- [x] Announcement rooms, forum rooms, reactions and link previews
- [x] File rooms (shared folders), drag-and-drop room order, separate kick permissions
- [x] Rules to enter (newcomer group, hidden or blurred rooms)
- [x] Game overlay, tray icon, friends, profile cards, game status, reply/edit in chat
- [x] Encrypted connections, voice and lives; server identity; abuse limits
- [x] Search, @mentions, custom status, custom sounds, push-to-talk rooms
- [x] Rooms to listen in: only the groups you pick can talk
- [x] Apps and servers of different versions work together (from 0.31): update either one first
- [x] The app opens as you left it: window size and place, panel widths, the page you had open and the chat dock
- [x] Private and friend chats are kept on your computer (never on a server), so they are still there after a restart
- [x] The app follows your audio devices: unplug and plug your headphones back and sound comes back on its own
- [x] Audit log, automatic backups, invite links; identities that can't be copied
- [x] Bots: accounts with tokens, WebSocket JSON API, music bots, examples
- [ ] Signed Windows installer and app (no "Windows protected your PC" warning)

Want to help with one of these? See [CONTRIBUTING.md](CONTRIBUTING.md).

## 🛠️ Building

```bash
cargo test --workspace                # all tests, including the server end-to-end test
cargo run  -p speak2much-server
cargo build -p speak2much --release   # client (needs CMake)
makensis installer/speak2much.nsi     # installer
```

Set `S2M_UPDATE_REPO=<owner>/<repo>` at build time to enable update checks against your fork's releases (CI does this automatically).

```
proto/      shared protocol (TCP bincode + UDP packet formats)
server/     tokio: control, voice relay, P2P signalling, live relay, server info + assets
client/
  audio.rs     capture → RNNoise/AGC → VAD/PTT → Opus → UDP → jitter → mix
  stream.rs    capture (DXGI on Windows) → I420 → OpenH264 → P2P UDP → reassembly → decode
  win_dup.cpp  Windows: screen capture through the GPU (desktop duplication)
  i18n.rs      gettext-style translations (locales/*.json)
  servers.rs   server list: public query, ping, logo/banner download + cache
  updater.rs   checks GitHub Releases and installs updates
  hotkeys.rs   global hotkeys (work in game)
  ui/          egui interface: onboarding, home, server view, options
docs/brand/   mascot, wordmark and default server logo as SVG
```

## 📄 License

[MIT](LICENSE) © SPEAK2MUCH contributors

<p align="center"><img src="docs/brand/mascot.png" width="120" alt="mascot"><br><sub>The monkey has no patience for lag. Neither should you.</sub></p>
