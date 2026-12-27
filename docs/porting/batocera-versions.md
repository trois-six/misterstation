---
type: Porting Notes
title: "Versions of a game as one entry"
description: "How the regional versions and clones of a game are grouped behind one entry of the game lists, as in Batocera: what tells that two files are one game, the default version, the choice at launch, and what it costs."
tags: [porting, batocera, gamelist, arcade, mra, clones, versions]
status: draft
sources:
  - { id: b-versions, resource: "https://github.com/batocera-linux/batocera-emulationstation/commit/874d7925", title: "Batocera EmulationStation: parent / clone groups" }
  - { id: distribution, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer", title: "MiSTer distribution (the _Arcade folder and its _alternatives)" }
---

# Versions of a game as one entry

GROUP GAME CLONES/VERSIONS (`GroupCloneGames`, off by default as in
Batocera) lists a game once, with its other versions behind the
entry[^b-versions]. With the setting off nothing is looked up or kept.

| Setting | Default | Row |
|---|---|---|
| `GroupCloneGames` | off | GAME COLLECTION SETTINGS > GROUP GAME CLONES/VERSIONS |
| `ShowVersionSelectorOnLaunch` | off | GAME COLLECTION SETTINGS > ASK WHICH VERSION TO LAUNCH |
| `ShowVersionsIcon` | on | the display settings of the game lists, and those of one system: SHOW MULTIPLE VERSIONS ICON |

The code is in `src/app/file_data/versions.rs` (the groups),
`src/app/mister/arcade_versions.rs` (a MiSTer's arcade folder) and
`src/app/guis/gui_game_versions.rs` (the two lists of versions).

# What makes two files one game

In this order:

1. **`<parent>`** in the gamelist, or PARENT GAME in the metadata editor:
   the path of the game this file is a version of. A path to a game that is
   not there leaves the file on its own.
2. **The arcade folder of a MiSTer.** The distribution puts one MRA per game
   at the top of `_Arcade` and its other versions in
   `_alternatives/_<game>/`[^distribution]. The folder's name tells the
   game, else the file's own name without what it has in parentheses. No
   file is read.
3. **The arcade database** (`arcaderoms.xml`, its `cloneof`) for the ROM sets
   of an arcade or Neo Geo system.

MAME's clones are not used for MRAs: The Empire Strikes Back is a clone of
Star Wars there, and grouping would hide a real game.

# The entry of a group

* The entry is the **default version**: the one chosen in the game menu
  (DEFAULT VERSION), kept as `<defaultversion>` by the parent, else the
  parent itself.
* A version in another folder than its parent is not listed there. A folder
  holding nothing else is not listed either, so `_alternatives` shows only
  what stands on its own. This is not in Batocera, which leaves empty
  folders.
* When the list leaves the parent out (hidden, or not matching a search),
  the first version left stands for the group.
* A collection groups the versions it holds.
* A version without a picture, video or logo shows its parent's. Deleting
  the version never deletes them.

Launching the entry launches the default version, or opens SELECT VERSION
with ASK WHICH VERSION TO LAUNCH; the save states offered are those of the
version launched. The game menu and its editor work on the default version.

The scraper adds what MAME's name has in parentheses to the name of an
arcade game that has none, so that the versions can be told apart.

# Batocera bugs fixed

* A version of a version belongs to the group of the first parent. Batocera
  makes two groups, and the last version is in no list.
* Games naming each other as parent are listed, not grouped. In Batocera
  they disappear.
* A hidden or filtered parent does not take its versions with it.
* Joining a netplay game launches the version the host plays, not the
  default one.

# Cost

The groups of a system are made on the first list that needs them, in one
pass over its games, and again after a game was added, removed or given
another parent. The arcade database is read (4.6 MB, not kept) only for a
system with ROM sets; a MiSTer's arcade folder needs only its file names.

Measured on the DE10-Nano with an arcade folder of 2,330 games, as the CPU
time of a whole start (two runs each, which differ by up to 0.25 s between
themselves):

| Arcade folder | Setting off | Setting on | Memory added |
|---|---|---|---|
| MRA files | 1.74 and 1.87 s | 1.95 and 1.78 s | 130 KB |
| ROM sets, with the database read | 1.74 and 1.84 s | 1.76 and 2.00 s | 220 KB |

[^b-versions]: Batocera EmulationStation
[^distribution]: MiSTer distribution
