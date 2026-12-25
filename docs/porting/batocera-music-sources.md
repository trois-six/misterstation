---
type: Porting Notes
title: Batocera music sources
description: How MiSTerStation adds Batocera's network music sources (internet radio, Plex, Jellyfin, Audius) to the menu music, natively on MiSTer and through batocera-musicd on Batocera, with the codecs, the failure rules, the costs and the differences from Batocera.
tags: [batocera, music, radio, plex, jellyfin, audius, streaming, web-api]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T09:15:00Z }
sources:
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
  - { id: core-audio, resource: /porting/core-audio.md, title: "Audio porting notes" }
  - { id: b-service, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/524720a75f386ce6628a096e55312ec5d0c4826a/es-app/src/services, title: "Batocera's services folder (MusicService, RestMusicService, HttpApi)" }
  - { id: b-audio, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/524720a75f386ce6628a096e55312ec5d0c4826a/es-core/src/AudioManager.cpp, title: "Batocera AudioManager.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/524720a75f386ce6628a096e55312ec5d0c4826a/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: b-musicd, resource: https://github.com/batocera-linux/batocera.linux/tree/66b10209d966c54dc7989525c6cf1ede21447cb7, title: "batocera.linux (batocera-musicd)" }
---

# Batocera music sources

Batocera's EmulationStation plays its menu music from the local files or
from a network source: **Internet Radio**, **Plex**, **Jellyfin** or
**Audius**[^b-service]. There, a Python service per source
(`batocera-musicd`, REST on 127.0.0.1, ports 3679 to 3682) finds the
music and has mpv play it[^b-musicd]. MiSTerStation has the same
sources, settings and web API routes, re-implemented from the behavior.

## Two backends

| | Where | Who streams and plays |
|---|---|---|
| Batocera's services | a Batocera installation whose service script exists for that source | `batocera-musicd`, driven over REST as its EmulationStation does |
| Native | everywhere else: MiSTer, an EmulationStation replacement, a Batocera without the services | one thread of MiSTerStation, no Python, no mpv, no daemon |

The native backend needs the feature `music`; a build without it (and
without Batocera's services) shows none of the rows.

| File | Role |
|---|---|
| `core/streaming/mod.rs` | the sources, the settings, the state of the UI thread |
| `core/streaming/daemon.rs` | Batocera's services |
| `core/streaming/{player,ring}.rs` | the native player's thread and its buffer |
| `core/streaming/{net,icy,codec}.rs` | HTTP, the titles inside a stream, the decoders |
| `core/streaming/{radio,audius,plex,jellyfin}.rs` | the playlists and tracks of each source |
| `core/streaming/account.rs` | the linked accounts and the pairing steps |
| `app/guis/gui_music_source.rs` | the menus and the MUSIC PLAYER |
| `app/services/http_music.rs` | the `/music` routes |

## Menus

In SOUND SETTINGS, after FRONTEND MUSIC[^b-menu]:

* MUSIC SOURCE: LOCAL FILES or a source, applied at once; it asks for an
  account or a playlist when the source has none;
* a page per source: ACCOUNT (LINK ACCOUNT, or LINKED AS and UNLINK
  ACCOUNT) and PLAYLIST; the radio's page shows where the user's own
  stations are read; Jellyfin's (native) has ACCEPT ANY CERTIFICATE;
* MUSIC PLAYER, not in Batocera: what plays, PLAY / PAUSE, NEXT TRACK,
  PREVIOUS TRACK, MUSIC SOURCE, MUSIC VOLUME. It is in QUICK ACCESS too;
* STREAM IN GAMES and MUSIC VOLUME IN GAMES on a Batocera installation
  with its services only (the owner's decision): on a MiSTer the core
  takes the sound device, so the rows are not shown.

There is no new button shortcut. L3 / R3 and SKIP TO THE NEXT SONG go to
the next track of a source as they do for the local files. The song
title popup shows the titles of a source, radio titles included.

Settings, with Batocera's keys: `audio.source` (empty: local files),
`audio.<source>.playlist`, `audio.stream_in_games`,
`audio.ingame_volume`.

## The native player

* The thread asks the source for its tracks, then streams and decodes
  one after another into a ring of 4 seconds that the audio device's
  callback empties, at the place where a local song is decoded. The
  callback never waits: an empty ring is silence. Playback starts with
  1.5 s buffered. The UI thread only gets posted events; stopping closes
  the socket and lets the thread end by itself.
* A core launch stops the music like the local one. Afterwards a radio
  joins the same station again, and a playlist goes on with the next
  track.
* PAUSE holds a track in place. For a radio it ends the stream, and
  resuming joins it live.

### Codecs

| Codec | Decoder | Builds |
|---|---|---|
| MP3 | `nanomp3`, already used for the local files | `music` |
| FLAC | `claxon`, the same | `music` |
| Ogg Vorbis | `lewton`, the same, with a small Ogg packet reader of ours for chained and unseekable streams | `music` |
| AAC, HE-AAC (ADTS) and Ogg Opus | FFmpeg's decoders, already linked into the DE10-Nano and Raspberry Pi builds for the videos | `ffmpeg` |
| HLS, MP4 / M4A, LATM, MPEG-TS | none | - |

In the study's sample of radio-browser.info's stations, MP3 was 70 to
80 %, AAC and HE-AAC 15 to 21 %, HLS 3 to 11 %, Ogg 0 to 3 %. HLS would
need a segment scheduler and an MPEG-TS or MP4 demuxer for the few
stations that offer nothing else: they are left out of the lists. Plex
and Jellyfin are asked for an MP3 transcode of what is not MP3, FLAC or
Ogg Vorbis, so the server does that work. `symphonia` (pure Rust AAC)
was not taken: its license is MPL-2.0 and FFmpeg is already there.

### Failures

* No network, no answer: 8 s to connect, 10 s without a byte, or less
  than 10 KB in 20 s of waiting end a request. Only the first music after
  the program starts waits up to 20 s for a network address, since a
  MiSTer's Wi-Fi comes up after the menu.
* A stream that drops while playing is opened again **once** (again only
  after 60 s of music), a file from where it was with `Range`.
* A track that does not play is skipped, five in a row at most, three
  when the servers do not answer at all.
* Then the source has failed: one message, the local music plays, and
  nothing is tried again until the user acts (MUSIC SOURCE, PLAYLIST,
  PLAY, a pairing).
* A source with no playlist, or no account, leaves the local music
  playing.
* **Clock**: HTTPS certificates cannot be checked with a clock before
  2026, so an HTTPS request then fails at once with a message about the
  date. The radio directory is asked over plain HTTP in that case, and
  plain HTTP servers work. ACCEPT ANY CERTIFICATE (off by default) is for
  the user's own Jellyfin server.

### Hostile answers

JSON is limited to 4 MiB, lists to 500 entries, redirections to 5,
playlist files found in place of a stream to 3 in a row and only to
`http(s)` addresses. Junk before the first audio frame is limited to
256 KB, an Ogg packet to 1 MiB. Titles lose their control, bidirectional
and private use characters and are cut at 200 characters.

## The sources

* **Radio**: the stations of radio-browser.info by genre, for the
  country of the interface's language, the top voted and the most
  listened. The user's own stations are read from
  `~/.emulationstation/music-sources/stations.m3u` (My stations): no
  directory is asked, so a station of the local network needs no
  internet.
* **Audius**: the trending tracks and playlists of its public API; no
  account.
* **Plex**: linked with a code entered on plex.tv. The servers found then
  are kept, so the music plays without the internet afterwards. Before
  a token is sent to a server, its `/identity` must give the machine
  identifier that plex.tv gave: another machine that took its address
  gets no token.
* **Jellyfin**: the server is found on the local network (one UDP
  broadcast, when the user opens LINK ACCOUNT) or typed. It is linked
  with Quick Connect, or a user name and a password, which is not kept.

### Tokens

An account is `~/.emulationstation/music-sources/<source>.cfg`, created
with mode 0600. A FAT or exFAT SD card has no permissions: there, anyone
who can read the card can read it. Tokens are sent in headers, never in
the address of a request, never follow a redirection, are hidden by
`core/utils/redact.rs` from the logs, and are in neither the web API nor
the diagnostics. Cover addresses, which would need one, are not given
for Plex and Jellyfin.

The services see the name "MiSTerStation" and a random identifier made
when an account is linked; no host name.

## Batocera's services

One thread while a source is selected: it runs the commands and asks
`/status` every second (every 5 s when the service does not answer), as
upstream. Selecting a source enables and starts its service
(`batocera-services`) and stops and disables the one it replaces. The
local music plays after 30 s without an answer, and the source comes back
by itself when the service does: it is on this machine. With STREAM IN
GAMES the service plays on during a game at MUSIC VOLUME IN GAMES;
otherwise it is paused before the game starts.

## Web API

The routes are listed at the top of `http_music.rs` and in the
[web API notes](batocera-web-api.md): `GET /music`, `/music/queue`,
`/music/sources`, `/music/playlists`, `/music/cover`, `POST
/music/toggle`, `/next`, `/previous`, `/skipto`, `/source`,
`/playlist`, `/volume`, `/ingamevolume`, `/ingames`. The web API's
access rules apply to them. During a game only a Batocera service that
plays on is shown and controlled.

## Costs

Unused (LOCAL FILES, the default): one setting read when the music
starts; no thread, file, connection or allocation.

| While a native source plays | |
|---|---|
| Threads | one, 512 KB of stack reserved, at nice 5; the HTTP library may use a short-lived one for a name lookup |
| Ring | 705 KB, fixed |
| Decoder and network buffers | about 100 KB (estimate); one FFmpeg decoder for AAC or Opus |
| Track list | 500 tracks at most, about 150 KB (estimate) |
| CPU, Vorbis | 5 to 8 % of one Cortex-A9 core (the estimate of the [audio notes](core-audio.md)[^core-audio]) |
| Network | 16 KB/s at 128 kbit/s |

Measured on the DE10-Nano on 2026-12-25 (61910d0c, volume at 0), over 12 s
each; the position advanced with the clock every time. CPU is a share of
one core; the audio device's thread takes 2 to 3 % more.

| Source | Music thread | Private memory at most (57.5 MB without music) | First second played after |
|---|---|---|---|
| MP3 128 kbit/s, local server | 3 % | 59.6 MB | 0.9 s |
| AAC 64 kbit/s, local server | 3 % | 60.3 MB | 1.3 s |
| Internet station listed as AAC+, 64 kbit/s, HTTPS | 7 % | 64.0 MB | 1.8 s |
| Internet station from Top voted | 5 % | 62.2 MB | 2.1 s |
| Audius, trending | 4 % | 63.7 MB | 3.7 s |

A game launched during the music ends its thread; back in the menu the
station played again after 3.6 s. A server stopped while it played: one
more try, then the source gave up, the interface answering all along.

## Deviations

| Batocera | MiSTerStation | Why |
|---|---|---|
| silence while a source has no account or playlist | the local music plays | the menu stays as it was |
| the service tries again for ever | one reconnection, then only the user | air-gapped rule: no network on its own |
| each play is reported to radio-browser | not reported | privacy, one connection only |
| the tags of a genre are searched in parallel | one after another | one thread |
| HLS and MP4 play (mpv) | not listed, or transcoded by the server | see "Codecs" |
| a QR code for pairing | the address and the code as text | small screens; the text is what is needed |
| a cover in the song title popup | the title only | a download and a decoding per track |
| `/music/cover` serves a song's picture | 404 | the local music's pictures are not read |
| the player is in the control center | MUSIC PLAYER window, and the [control center](batocera-control-center.md) on a Batocera installation | MiSTer has no control center |

## Tests

A local server stands for the services: slow, silent, dropped and
malformed streams, wrong types, playlist files, redirections, old "ICY
200 OK" servers, hostile titles, refused accounts, a clock at 1970, a
Plex server replaced by another machine, Jellyfin's pairing with a wrong
password, and a fake `batocera-musicd`. The menus and the `/music` routes
have theirs.

Not checked against the real thing: a Plex server (the transcode
address above all), a Jellyfin server, real `batocera-musicd` services,
and the sound itself on a DE10-Nano (measured with the volume at 0).

[^upstream]: Batocera upstream review, December 2026
[^core-audio]: Audio porting notes
[^b-service]: Batocera's music services
[^b-audio]: Batocera AudioManager
[^b-menu]: Batocera GuiMenu
[^b-musicd]: batocera-musicd
