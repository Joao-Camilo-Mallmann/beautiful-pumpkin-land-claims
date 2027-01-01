<p align="center">
  <img src="docs/images/banner.webp" width="100%" alt="Illustration of a Minecraft village seen from above, with four plots of land outlined by solid, dashed, dotted and striped borders">
</p>

<h1 align="center">Beautiful Pumpkin Land Claims</h1>

<p align="center">
  <b>A Minecraft server plugin that shows whose land is whose, right on the ground.</b><br>
  Made for the student-run server of DATI, the IT students' association at Univates, in Brazil.
</p>

<p align="center">
  <a href="https://youtu.be/_gzaqKG3nE4"><b>Watch the video</b></a> ·
  <a href="https://www.linkedin.com/feed/update/urn:li:activity:7543375276383322112/"><b>Read the story on LinkedIn</b></a> ·
  <a href="#install"><b>Install</b></a>
</p>

<p align="center">
  <a href="https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims/actions/workflows/ci.yml"><img src="https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <img src="https://img.shields.io/badge/Minecraft-26.4.1_Java-3c8527" alt="Minecraft 26.4.1 Java">
  <img src="https://img.shields.io/badge/Rust-WASM_plugin-e05d44" alt="Rust WASM plugin">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2496ed" alt="MIT license"></a>
</p>

## The problem, and the fix

![Two views of the same spot in the game. Before: two houses and no sign of who owns the land. After: a solid border marks your land and a dashed one marks your clan's](docs/images/before-after.webp)

On a shared server, players claim land so nobody else can break what they build. But the borders were invisible. I would find a nice spot and have to type commands and compare coordinates to know if it was free.

I redesigned that around one rule: **look at the ground and understand.**

| What was hard for players | What they get now |
|---|---|
| Is this spot taken? | Borders on the ground while you hold the shovel |
| Whose is it? | One pattern per type of owner, readable without color |
| How big will mine be? | A preview that grows as you walk, with size and cost |
| Which command was it? | `/claim` opens a menu you can click |
| Did I just delete my land? | Deleting always asks first |

## Watch it

<p align="center">
  <a href="https://youtu.be/_gzaqKG3nE4"><img src="docs/images/video.jpg" width="720" alt="Watch the 90-second demo on YouTube"></a><br>
  <a href="https://youtu.be/_gzaqKG3nE4">90 seconds, recorded in game</a>
</p>

## See it in the game

**Every owner has a pattern.** Solid is yours, dashed is your clan's, dotted is a friend's, striped is somebody else's.

<p align="center">
  <img src="docs/images/patterns.webp" width="620" alt="Four claims seen from above: solid, dashed, striped and dotted borders">
</p>

**You see the claim before you make it.** Click one corner, walk, click the other.

![Walking around a lake while the white preview of the new claim grows](docs/images/preview.webp)

**It is hard to get wrong.** Buttons instead of commands, and a question before anything is lost.

<p align="center">
  <img src="docs/images/menu.webp" width="480" alt="The /claim menu in chat, with clickable buttons"><br><br>
  <img src="docs/images/delete-confirm.webp" width="640" alt="The confirmation shown before a claim is deleted, with Confirm and Cancel buttons">
</p>

The small text in the animation and in the video is from the Portuguese version, which the players of this server speak.

**Each player reads their own language.** The plugin follows the language of each player's game: English, Brazilian Portuguese and Spanish, with a partial Thai. Anything else gets English. Commands are in English for everybody, and [you can add a language](#more-details) without touching the code.

## Install

The plugin runs on [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), a Minecraft server written in Rust. It is not a client mod, and it does not run on Paper or Spigot.

You need [Rust](https://rustup.rs) and a Pumpkin server on release `0.3.1+26.4.1-26.70`. Plugins must be built for the release your server runs: for Pumpkin 0.2.2, use version 0.10.1 of this plugin (commit [`057becd`](https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims/tree/057becd)).

```bash
git clone https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims
cd beautiful-pumpkin-land-claims
cargo build --release --target wasm32-wasip3 -p claims
```

1. Copy `target/wasm32-wasip3/release/claims.wasm` to your server's `plugins/` folder.
2. Optional: copy [`examples/config.toml`](examples/config.toml) to `plugins/data/claims/config.toml`.
3. Start the server. Pumpkin asks about two permissions, which let the plugin read and write its own data. Type `y` for each one.
4. Join and type `/claim shovel` to get the shovel.

If your server has no interactive console, such as Docker or a hosting panel, Pumpkin skips the plugin instead of asking. Allow it in `pumpkin.toml`:

```toml
[plugins.overrides.claims]
allowed_permissions = ["fs.read.data", "fs.write.data"]
```

Tested on an unmodified Pumpkin `0.3.1+26.4.1-26.70` with bots playing the game: 25 scenarios, 297 checks, no failures.

## More details

<details>
<summary><b>Commands</b></summary>

| Command | What it does |
|---|---|
| `/claim` | Opens the menu |
| `/claim shovel` | Gives you the claim shovel |
| `/claim max` | Previews the biggest claim that fits here |
| `/claim create 20` | Claims 20 x 20 around you |
| `/claim show` | Keeps the borders on without the shovel |
| `/claim info` | Whose land this is and who can build |
| `/claim list` | All of your claims |
| `/claim friend <name>` | Lets a friend build. Add `chests` or `doors` to allow only that. Tab shows who is online |
| `/claim remove <name>` | Takes that permission back |
| `/claim delete` | Deletes the claim you are in, after asking |
| `/claim help` | Explains everything, step by step |

The Portuguese words of earlier versions (`/claim pa`, `/claim amigo`, ...) still work.

Staff also have `/deleteclaim`, `/ignoreclaims`, `/adjustclaimblocks`, `/transferclaim` and `/claims reload`.

</details>

<details>
<summary><b>Languages</b></summary>

With `language = "auto"` in `config.toml`, the default, each player reads the language of their game. Write `en`, `pt_br`, `es` or `th` to use one for everybody.

To add a language or change a text:

1. Copy [`claims/lang/en.toml`](claims/lang/en.toml) to `plugins/data/claims/lang/`, named after the language code of the game: `de.toml`, `fr.toml`.
2. Translate the texts you want. What you leave out stays in English.
3. Run `/claims reload`. The console says if something in the file is wrong.

Coming from an earlier version? `language = "en"` used to show Portuguese. Now it means English: change it to `auto` or `pt_br`.

</details>

<details>
<summary><b>How it works</b></summary>

```mermaid
flowchart TD
    A["Player holds the shovel"] --> B["Find the claim here and its nearest neighbors"]
    B --> C{"Who owns it?"}
    C -->|me| D["solid"]
    C -->|my clan| E["dashed"]
    C -->|a friend| F["dotted"]
    C -->|someone else| G["striped"]
    D --> H["Send fake glass blocks to this player only"]
    E --> H
    F --> H
    G --> H
    H --> I["Shovel away: show the real blocks again"]
```

| Path | What is in it |
|---|---|
| [`claims/src/land.rs`](claims/src/land.rs) | The rules: claims, permissions and claim blocks. Plain Rust, tested without a server |
| [`claims/src/plugin/visual.rs`](claims/src/plugin/visual.rs) | Borders, previews and the bar above the hearts |
| [`claims/src/plugin/tool.rs`](claims/src/plugin/tool.rs) | The claim shovel |
| [`claims/src/plugin/commands.rs`](claims/src/plugin/commands.rs) | `/claim` and the clickable menu |
| [`claims/src/plugin/events.rs`](claims/src/plugin/events.rs) | Protection: blocks, explosions, pistons, fluids and fire |
| [`claims/lang/`](claims/lang) | Every text players read, one file per language |
| [`common/`](common) | Helpers shared by the original plugin collection |

</details>

<details>
<summary><b>Performance</b></summary>

The borders are fake blocks sent only to the player who is looking. The world never changes.

<img src="docs/images/performance.webp" width="720" alt="Average time to draw the borders. With 50 test players it fell from 16.65 to 3.94 milliseconds">

Measured on the Minevates test setup with 13 plugins running. With 50 players looking at borders, the average drawing time fell from 16.65 ms in my first version to 3.94 ms.

</details>

<details>
<summary><b>Tests</b></summary>

```bash
cargo test --workspace
```

The unit tests cover the rules. The plugin also went through 25 scenarios with bots playing the game on an unmodified Pumpkin 0.3.1, with 297 checks and no failures: borders, previews, the shovel, the menu, each level of friend, blocks, chests, doors, item frames, animals, fights between players, water, lava, fire, TNT, pistons, survival mode, the Nether, a first start without a config, five languages at once, restarts and 40 players at once. Most of the scripts come [from the Minevates repository](https://github.com/mateusrovedaa/minevates/tree/main/tests/bots).

The builds of `clans` and `regions` at hand were for the older plugin API, which Pumpkin 0.3 does not load, so stand-ins that give the same answers took their place.

</details>

<details>
<summary><b>Good to know</b></summary>

- Minecraft Java only.
- The example config turns claims on only in the overworld. Without a config, they are allowed in every world.
- Clan borders need the `clans` plugin from the original collection, which has to be built for Pumpkin 0.3 too. Without it, everything else works.

</details>

## Credits

This is a standalone version of work I did for the DATI server, called Minevates. It builds on other people's code:

- **[MCSV](https://github.com/artmasster/pumpkin-plugins)** wrote the original claims plugin, as part of a collection of plugins for Pumpkin.
- **[Mateus Roveda](https://github.com/mateusrovedaa/minevates)** runs the Minevates server for DATI, adapted the plugin for it, suggested patterns for colorblind players and reviewed my work.
- **João Camilo Mallmann** designed the player experience: the borders, the live preview, the shovel, the menu and the confirmations. I had AI write the code, then tested it in game and reworked it until it felt right.

The change was merged into the server in [Minevates pull request 121](https://github.com/mateusrovedaa/minevates/pull/121).

The banner is an AI illustration based on in-game captures. Every other picture is the real game.

Released under the [MIT license](LICENSE). Minevates is a student project with no official ties to the university. Not affiliated with Mojang or Microsoft.
