<p align="center">
  <img src="docs/images/banner.webp" width="100%" alt="A Minecraft village where every plot of land has a colored border on the ground, with the title See the land before you build">
</p>

<h1 align="center">Beautiful Pumpkin Land Claims</h1>

<p align="center">
  <a href="https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims/actions/workflows/ci.yml"><img src="https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <img src="https://img.shields.io/badge/Minecraft-26.3_Java-3c8527" alt="Minecraft 26.3 Java">
  <img src="https://img.shields.io/badge/Rust-WASM_plugin-e05d44" alt="Rust WASM plugin">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2496ed" alt="MIT license"></a>
</p>

<p align="center">
  <b>A plugin for Minecraft servers that shows players whose land is whose, right on the ground.</b><br>
  Players protect the land where they build, and nobody else can break it. It runs on the server, so players install nothing: they join with the normal game.
</p>

<p align="center">
  <a href="#watch-it">Watch it</a> ·
  <a href="#what-players-get">What players get</a> ·
  <a href="#install">Install</a> ·
  <a href="#commands">Commands</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#credits">Credits</a>
</p>

---

## The problem

I was playing on my university's Minecraft server and kept hitting the same wall. I would find a nice spot to build and have no idea if it already had an owner, or where my own land ended. The answer was there, but only in chat commands and coordinates.

So I redesigned that part of the game around one idea: **the player should look at the ground and understand.**

![Walking through the village with the shovel in hand while borders light up around each house](docs/images/neighborhood.webp)

## Watch it

<a href="https://youtu.be/_gzaqKG3nE4"><img src="docs/images/video.jpg" width="640" alt="Watch the 90-second demo on YouTube"></a>

A 90-second tour, recorded in game: [youtu.be/_gzaqKG3nE4](https://youtu.be/_gzaqKG3nE4)

## What players get

### Every owner has a pattern

Grab the shovel and the borders appear. Put it away and they are gone.

| Whose land | Pattern | Color |
|---|---|---|
| Yours | solid | light blue |
| Your clan's | dashed | dark blue |
| A friend's | dotted | yellow |
| Somebody else's | striped | orange and black |

The pattern alone tells you the owner, so it also works for colorblind players.

<p align="center">
  <img src="docs/images/patterns.webp" width="620" alt="Four claims seen from above: solid, dashed, striped and dotted borders">
</p>

### You see the claim before you make it

Click one corner and walk. The white preview grows with you, and the bar above your hearts shows the size, the cost and whether it is allowed. Click the opposite corner to confirm.

![Walking around a lake while the white preview of the new claim grows](docs/images/preview.webp)

In a hurry? `/claim max` draws the biggest claim that fits where you are standing and waits for your OK.

### Hard to get wrong

<img src="docs/images/menu.webp" width="560" alt="The /claim menu in chat, with clickable buttons">

<img src="docs/images/delete-confirm.webp" width="760" alt="The confirmation shown before a claim is deleted, with Confirm and Cancel buttons">

- `/claim` opens a menu with clickable buttons, so there is nothing to memorize.
- Deleting land always asks first, and the button only works for the claim it was asked about.
- The shovel cannot break blocks, hurt anyone or be melted into gold. Throw it away and it disappears.

> In-game text is in Brazilian Portuguese, because that is what the players speak.

## Light on the server

The borders are fake blocks sent only to the player who is looking. The world never changes. My first version used a lot more server time, so I measured it with bots and reworked it.

<img src="docs/images/performance.webp" width="720" alt="Average time to draw the borders. With 50 test players it fell from 16.65 to 3.94 milliseconds">

*Measured on the Minevates test setup with 13 plugins running. With 50 players looking at borders, the average drawing time fell from 16.65 ms to 3.94 ms.*

## Install

The plugin runs on [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), a Minecraft server written in Rust. It is not a client mod, and it does not run on Paper or Spigot.

You need [Rust](https://rustup.rs) and a Pumpkin server on release `0.2.2+26.3-26.60`. Plugins must be built for the release your server runs.

```bash
git clone https://github.com/Joao-Camilo-Mallmann/beautiful-pumpkin-land-claims
cd beautiful-pumpkin-land-claims
cargo build --release --target wasm32-wasip2 -p claims
```

1. Copy `target/wasm32-wasip2/release/claims.wasm` to your server's `plugins/` folder.
2. Optional: copy [`examples/config.toml`](examples/config.toml) to `plugins/data/claims/config.toml`.
3. Start the server, join, and type `/claim pa` to get the shovel.

> So far this has been tested on the Minevates build of Pumpkin. A run on an unmodified release is in progress.

## Commands

| Command | What it does |
|---|---|
| `/claim` | Opens the menu |
| `/claim pa` | Gives you the claim shovel |
| `/claim max` | Previews the biggest claim that fits here |
| `/claim criar 20` | Claims 20 x 20 around you |
| `/claim ver` | Keeps the borders on without the shovel |
| `/claim info` | Whose land this is and who can build |
| `/claim amigo <name>` | Lets a friend build |
| `/claim remover <name>` | Takes that permission back |
| `/claim apagar` | Deletes the claim you are in, after asking |
| `/claim ajuda` | Explains everything, step by step |

Staff also have `/deleteclaim`, `/ignoreclaims`, `/adjustclaimblocks`, `/transferclaim` and `/claims reload`.

## How it works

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
| [`common/`](common) | Helpers shared by the original plugin collection |

### Tests

```bash
cargo test --workspace
```

The unit tests cover the rules. On the Minevates server the same code also went through 25 scenarios with bots playing the game, with 295 checks and no failures. Those scripts live [in the Minevates repository](https://github.com/mateusrovedaa/minevates/tree/main/tests/bots).

## Good to know

- Minecraft Java only.
- Clan borders need the `clans` plugin from the original collection. Without it, everything else works.
- On a Pumpkin without the Minevates patches, explosions and pistons are checked against claims in every world instead of only their own. Protection stays on the safe side.

## Credits

This is a standalone version of work I did for a real server. It builds on other people's code:

- **[MCSV](https://github.com/artmasster/pumpkin-plugins)** wrote the original claims plugin, as part of a collection of plugins for Pumpkin.
- **[Mateus Roveda](https://github.com/mateusrovedaa/minevates)** runs the Minevates server, adapted the plugin for it, suggested patterns for colorblind players and reviewed my work.
- **João Camilo Mallmann** designed the player experience: the borders, the live preview, the shovel, the menu and the confirmations. I had AI write the code, then tested it in game and reworked it until it felt right.

The change was merged into the server in [Minevates pull request 121](https://github.com/mateusrovedaa/minevates/pull/121).

Released under the [MIT license](LICENSE). Not affiliated with Mojang or Microsoft.
