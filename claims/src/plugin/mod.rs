//! Pumpkin WASM glue for Claims. MINEVATES PATCH: split out of `plugin.rs`.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

use mcsv_common as c;
use pumpkin_plugin_api::command::CommandSender;
use pumpkin_plugin_api::permission::{Permission, PermissionDefault, PermissionLevel};
use pumpkin_plugin_api::permissions::{FS_READ_DATA, FS_WRITE_DATA};
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::scheduler::schedule_repeating_task;
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, register_plugin};

use crate::land::{self, Book, Claim, Config, Ledger, Problem};
use crate::lang::{Lang, Langs};

mod commands;
mod events;
mod tool;
mod visual;

pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");
pub(super) const NS: &str = "claims";
pub(super) const PREFIX: &str = "&8[&bClaims&8]&r ";
pub(super) const ADMIN_VERBS: &[&str] = &["deleteclaim", "ignoreclaims", "adjustclaimblocks", "transferclaim"];

/// MINEVATES PATCH: the claim `/claim max` is showing on the ground, waiting for `/claim confirm`.
pub(super) struct Pending {
    pub(super) dim: String,
    /// x1, z1, x2, z2
    pub(super) rect: (i32, i32, i32, i32),
    pub(super) until: u64,
}

/// What a player is doing with the claim tool, and the marker blocks they are being shown.
#[derive(Default)]
pub(super) struct Session {
    pub(super) first: Option<(String, i32, i32)>,
    /// Claim being resized and the corner that stays.
    pub(super) resize: Option<(u64, (i32, i32))>,
    pub(super) pending: Option<Pending>,
    /// MINEVATES PATCH: the claim `/claim delete` asked about, and until when the answer counts.
    /// With the corners it had then: a claim made bigger since is not the one the player agreed to delete.
    pub(super) deleting: Option<(u64, (i32, i32, i32, i32), u64)>,
    /// MINEVATES PATCH: claim IDs pinned for 20 s after explicit actions (`/claim`, `/claiminfo`), never by the shovel.
    pub(super) pinned: HashMap<u64, u64>,
    /// MINEVATES PATCH: optional client-side center marker blocks (only populated when `center-markers = true`).
    pub(super) center_marks: HashMap<(i32, i32, i32), u16>,
    /// MINEVATES PATCH: suppress re-sending a broken/clicked center block for a few seconds.
    pub(super) suppressed_centers: HashMap<(i32, i32, i32), u64>,
    /// MINEVATES PATCH: manual `/claim show` toggle to keep nearby claim radar active without holding the shovel.
    /// `None` = the player never chose, `border-always` decides.
    pub(super) radar_on: Option<bool>,
    /// MINEVATES PATCH: where the player was on the last tick, and when to send every border block again: after
    /// joining or a teleport the client drops blocks of chunks it does not have yet.
    pub(super) last_pos: Option<(String, i32, i32)>,
    pub(super) resend_at: u64,
    /// MINEVATES PATCH: last claim id the player stood in, for enter/leave action bar notices.
    pub(super) last_claim: Option<u64>,
    pub(super) last_click: Option<((i32, i32, i32), u64)>,
    /// MINEVATES PATCH: global tool/stick click cooldown (ms), `/claim max` cooldown, and action-bar dedup.
    pub(super) last_click_ms: u64,
    pub(super) last_max_at: u64,
    pub(super) last_bar: (String, u64),
    pub(super) last_deny_at: u64,
    /// MINEVATES PATCH: when the player was last told that the old shovel no longer marks corners.
    pub(super) last_hint_at: u64,
    /// MINEVATES PATCH: what the debug log last said: claim stood in, claims drawn, glass on.
    pub(super) debug_seen: (Option<u64>, usize, bool),
    /// MINEVATES PATCH: cached `max_square_radius` per `(dim, x, z, free, book_version)` to skip scans when standing still.
    pub(super) last_max_sq: Option<(String, i32, i32, i64, u64, Result<land::MaxSquare, Problem>)>,
    /// MINEVATES PATCH: what the lines on screen were drawn from (`visual::on_tick`). While it stays the same the
    /// player is not drawn again, until `redraw_at`. `None` = draw again on the next tick.
    pub(super) drawn: Option<u64>,
    pub(super) redraw_at: u64,
    /// MINEVATES PATCH: whose claims were drawn (a number per mix of relations), the ground under the lines, column by column, and the
    /// next one to look at again (`visual::check_ground`).
    pub(super) relations: u32,
    pub(super) cols: Vec<(i32, i32, visual::Column)>,
    pub(super) col_at: usize,
}

impl Session {
    /// MINEVATES PATCH: a line of this player goes over this column.
    pub(super) fn has_column(&self, x: i32, z: i32) -> bool {
        self.cols.iter().any(|c| (c.0, c.1) == (x, z))
    }
}

pub(super) struct State {
    pub(super) cfg: Config,
    pub(super) book: Book,
    pub(super) ledgers: BTreeMap<String, Ledger>,
    pub(super) sessions: HashMap<String, Session>,
    /// Admins who switched protection off for themselves.
    pub(super) ignoring: HashSet<String>,
    /// Arrows in flight: arrow entity id to (shooter entity id, forget after this second).
    pub(super) arrows: HashMap<i32, (i32, u64)>,
    pub(super) dirty: bool,
    pub(super) secs: u64,
    /// MINEVATES PATCH: half-second tick counter for smooth time-sliced particle emission.
    pub(super) ticks: u64,
    /// MINEVATES PATCH: optional relation-specific center marker block state IDs.
    pub(super) mark_mine: u16,
    pub(super) mark_clan: u16,
    pub(super) mark_other: u16,
    pub(super) mark_preview: u16,
    /// MINEVATES PATCH: `(edge, corner, carpet)` block states of the borders: mine, clan, trusted, other, valid and
    /// invalid preview. The carpet is the line where one layer of snow covers the ground.
    pub(super) border_ids: [(u16, u16, u16); 6],
    /// MINEVATES PATCH: 10-second cache of the ground a border finds in a column and what it may draw there.
    pub(super) border_y_cache: HashMap<String, HashMap<(i32, i32), (visual::Column, u64)>>,
    pub(super) draw: DrawStats,
    /// MINEVATES PATCH: columns where a player broke or placed a block, and the millisecond to look again from.
    pub(super) ground_recheck: Vec<(String, i32, i32, u64)>,
    /// MINEVATES PATCH: the player the next drawing starts with, when the last one ran out of time: their key, and the
    /// place they had in the list.
    pub(super) draw_from: Option<(String, usize)>,
    /// MINEVATES PATCH: of the drawing of the player at hand, whether a chunk under it was not loaded and the columns it
    /// looked at.
    pub(super) draw_missing: bool,
    pub(super) draw_cols: Vec<(i32, i32, visual::Column)>,
    /// MINEVATES PATCH: what each block state means to a border looking for the ground, asked of the server once.
    pub(super) ground_kinds: HashMap<u16, land::Ground>,
    /// MINEVATES PATCH: light shown under the glass: over bare dirt its colour looks muddy, and at night it is lost.
    pub(super) border_base: u16,
    /// MINEVATES PATCH: the dark half of a zebra line.
    pub(super) border_black: u16,
    /// MINEVATES PATCH: short-lived cache of `get_top_block_y` per `dim -> (x, z)` when `center_markers = true`.
    pub(super) top_y_cache: HashMap<String, HashMap<(i32, i32), (i32, u64)>>,
    /// Player key to (clan tag, asked at this second, asked for the permission to build), from the Clans plugin.
    pub(super) clans: HashMap<String, (Option<String>, u64, bool)>,
    /// MINEVATES PATCH: peaceful clans (issue #103), asked of the Clans plugin every 10 s.
    pub(super) pacificos: Vec<land::Pacifico>,
    /// Player key to the peaceful clan whose land they stand on (for the warning on entering).
    pub(super) vistos: HashMap<String, Option<String>>,
    /// Griefing tries on peaceful land, for the staff. Sent from the tick.
    pub(super) alertas: Vec<Alert>,
    /// Player key to the second of their last alert (one per 30 s).
    pub(super) alertado: HashMap<String, u64>,
}

/// Who tried to change something on peaceful land, and where: each one of the staff reads it in their language.
pub(super) struct Alert {
    pub(super) name: String,
    pub(super) tag: String,
    pub(super) world: String,
    pub(super) x: i32,
    pub(super) z: i32,
}

impl Alert {
    pub(super) fn text(&self, l: &Lang) -> String {
        l.t("alert-peaceful", &[("name", &self.name), ("tag", &self.tag), ("world", &self.world), ("x", &self.x), ("z", &self.z)])
    }
}

/// The languages. Apart from `STATE`, so that any handler can say something in the right one. Locked only inside `lang_of`
/// and `load`.
static LANGS: Mutex<Option<Langs>> = Mutex::new(None);

/// The language of a player, or of the server: for the console and the other plugins.
pub(super) fn lang_of(p: Option<&Player>) -> Lang {
    let locale = p.map(Player::get_locale);
    let mut guard = LANGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let langs = guard.get_or_insert_with(|| Langs::new("auto", &[]).0);
    locale.map_or_else(|| langs.server(), |locale| langs.of(&locale))
}

/// A short text above the hearts, in the language of the player.
pub(super) fn say_bar(p: &Player, text: &str) {
    c::action_bar(p, &lang_of(Some(p)).s(text));
}

pub(super) static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Never blocks: WASM has one thread. Since Pumpkin 0.3 another handler may run whenever one waits for the server, so
/// this is never held across an `.await` (CI checks it: `clippy::await_holding_lock`). What the server has to say is asked
/// before locking, and what it has to do is done after.
pub(super) fn try_lock() -> Option<std::sync::MutexGuard<'static, Option<State>>> {
    match STATE.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// MINEVATES PATCH: why the plugin did something, for a server started with `RUST_LOG=debug`.
/// Only on actions and changes, never on every tick (the cost of the lines is one line every 10 s).
pub(super) fn debug(message: &str) {
    c::log_debug(&format!("claims: {message}"));
}

pub(super) fn key(p: &Player) -> String {
    let id = p.get_id();
    format!("{:016x}{:016x}", id.high, id.low)
}

pub(super) fn now_us() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64)
}

/// MINEVATES PATCH: what drawing the lines cost since the last debug line about it (one every 10 s).
#[derive(Default)]
pub(super) struct DrawStats {
    pub(super) runs: u32,
    pub(super) total_us: u64,
    pub(super) worst_us: u64,
    /// Columns of ground looked up in the world, and how often the memory of them was emptied.
    pub(super) scans: u32,
    pub(super) wipes: u32,
    /// Block changes sent to players.
    pub(super) sent: u32,
    /// Times a player's lines were made again, and times a player was left for the next tick (`TICK_BUDGET_US`).
    pub(super) drawn: u32,
    pub(super) late: u32,
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub(super) fn load() -> Config {
    let cfg = c::load_config::<Config>("config.toml").cleaned();
    let (langs, said) = Langs::new(&cfg.language, &own_languages());
    for line in said {
        c::log_info(&line);
    }
    *LANGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(langs);
    cfg
}

/// The languages the server added or changed: each `lang/<code>.toml` in the folder of the plugin, and what is in it.
fn own_languages() -> Vec<(String, String)> {
    let Ok(dir) = std::fs::read_dir(c::data_path("lang")) else { return Vec::new() };
    let mut files: Vec<(String, String)> = dir
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let code = name.strip_suffix(".toml")?;
            match std::fs::read_to_string(file.path()) {
                Ok(text) => Some((code.to_owned(), text)),
                Err(e) => {
                    c::log_info(&format!("lang/{name} was not read: {e}"));
                    None
                }
            }
        })
        .collect();
    // `pt` before `pt_pt`, which is made on top of it
    files.sort();
    files
}

/// MINEVATES PATCH: a file that could not be written leaves the state dirty, so the next turn tries again (it was
/// taken as saved).
pub(super) fn save(st: &mut State) -> Result<(), String> {
    let written = [("claims.json", c::save_json("claims.json", &st.book)), ("players.json", c::save_json("players.json", &st.ledgers))];
    let failed: Vec<&str> = written.iter().filter(|(_, ok)| !ok).map(|(file, _)| *file).collect();
    st.dirty = !failed.is_empty();
    if failed.is_empty() {
        return Ok(());
    }
    let message = format!("could not write {}", failed.join(" and "));
    c::log_info(&message);
    Err(message)
}

pub(super) fn free(st: &State, k: &str) -> i64 {
    land::free_blocks(&st.cfg, st.ledgers.get(k), st.book.used(k))
}

pub(super) fn problem(l: &Lang, p: &Problem) -> String {
    match p {
        Problem::World => l.s("problem-world"),
        Problem::TooNarrow(n) => l.t("problem-narrow", &[("n", n)]),
        Problem::TooSmall(n) => l.t("problem-small", &[("n", &l.num(*n))]),
        Problem::TooBig => l.s("problem-big"),
        Problem::Overlaps(who) => l.t("problem-overlaps", &[("who", who)]),
        Problem::NeedBlocks(n) => l.t("problem-balance", &[("n", &l.num(*n))]),
        Problem::Protected(id) => l.t("problem-protected", &[("id", id)]),
        Problem::TooMany(n) => l.t("problem-too-many", &[("n", n)]),
    }
}

/// MINEVATES PATCH: concise error text for the live action bar.
pub(super) fn short_problem(l: &Lang, p: &Problem) -> String {
    match p {
        Problem::World => l.s("short-world"),
        Problem::TooNarrow(n) => l.t("short-narrow", &[("n", n)]),
        Problem::TooSmall(n) => l.t("short-small", &[("n", &l.num(*n))]),
        Problem::TooBig => l.s("short-big"),
        Problem::Overlaps(who) => l.t("short-overlaps", &[("who", who)]),
        Problem::NeedBlocks(n) => l.t("short-balance", &[("n", &l.num(*n))]),
        Problem::Protected(id) => l.t("short-protected", &[("id", id)]),
        Problem::TooMany(n) => l.t("short-too-many", &[("n", n)]),
    }
}

pub(super) fn describe(l: &Lang, cl: &Claim) -> String {
    l.t(
        "describe",
        &[
            ("owner", &cl.owner_name), ("w", &(cl.x2 - cl.x1 + 1)), ("d", &(cl.z2 - cl.z1 + 1)), ("area", &l.num(cl.area())),
            ("x1", &cl.x1), ("x2", &cl.x2), ("z1", &cl.z1), ("z2", &cl.z2),
        ],
    )
}

/// MINEVATES PATCH: how old a clan answer may be, in seconds. 30 s, as on `main`: every question is a call to the `clans`
/// plugin.
const CLAN_SECS: u64 = 30;

/// What a clan answer is for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ClanFor {
    /// The drawing and the action bar.
    Show,
    /// The permission to build.
    Build,
}

/// MINEVATES PATCH: whether the Clans plugin has to be asked again about this player. An answer asked for the drawing does
/// not decide the permission: the bar asks as soon as somebody steps on a claim, and who joined the clan standing there was
/// refused for up to 30 s, which did not happen on `main`.
pub(super) fn clan_stale(st: &State, k: &str, for_: ClanFor) -> bool {
    !st.clans.get(k).is_some_and(|(_, at, build)| c::now_secs() < at + CLAN_SECS && (*build || for_ == ClanFor::Show))
}

/// Ask the Clans plugin about these players, those whose answer is still good left out. Call it before locking the state.
pub(super) async fn refresh_clans(keys: &[String], for_: ClanFor) {
    for k in keys {
        if !try_lock().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| clan_stale(st, k, for_)) {
            continue;
        }
        let answer = c::ipc("clans", &serde_json::json!({ "kind": "clan", "player": k })).await;
        let tag = answer.and_then(|v| v.get("tag")?.as_str().map(str::to_owned));
        // A permission may have been asked while this waited: an answer for the drawing does not take its place
        if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut())
            && clan_stale(st, k, for_)
        {
            st.clans.insert(k.clone(), (tag, c::now_secs(), for_ == ClanFor::Build));
        }
    }
}

/// Clan tag of a player, as `refresh_clans` last heard it. For the permission only a recent answer asked for it counts,
/// with 5 s more than it is asked again after: it was good when the question was asked.
pub(super) fn clan_tag(st: &State, k: &str, for_: ClanFor) -> Option<String> {
    let (tag, at, build) = st.clans.get(k)?;
    if for_ == ClanFor::Build && !(*build && c::now_secs() < at + CLAN_SECS + 5) {
        return None;
    }
    tag.clone()
}

/// Both players are in the same clan, for the permission to build.
pub(super) fn same_clan(st: &State, a: &str, b: &str) -> bool {
    let ta = clan_tag(st, a, ClanFor::Build);
    ta.is_some() && ta == clan_tag(st, b, ClanFor::Build)
}

/// MINEVATES PATCH: no claim on a region of the server where building is refused (a /claim had made one inside the
/// spawn: it blocked a Christmas present and the spawn's doors and buttons for everybody). Asked of the regions plugin.
/// ponytail: no answer (regions not installed, or busy that instant) lets the claim through; refuse then if it matters.
async fn regions_allow(area: &Area) -> Result<(), Problem> {
    let ask = serde_json::json!({ "kind": "area", "flag": "build", "world": area.dim, "x1": area.a.0, "z1": area.a.1, "x2": area.b.0, "z2": area.b.1, "player": area.k });
    let answer = c::ipc("regions", &ask).await;
    match answer.as_ref().and_then(|a| a.get("regions")?.as_array()?.first()) {
        Some(id) => Err(Problem::Protected(id.as_str().unwrap_or_default().to_owned())),
        None => Ok(()),
    }
}

/// Two corners a player wants to claim.
#[derive(Clone, PartialEq)]
pub(super) struct Area {
    pub(super) k: String,
    pub(super) dim: String,
    pub(super) a: (i32, i32),
    pub(super) b: (i32, i32),
}

/// What a command or a click with the shovel needs from the server or from another plugin. It is asked with the state
/// unlocked; the work itself is one piece, so a balance is checked and spent without anything in between.
#[derive(Default)]
pub(super) struct Answers {
    pub(super) admin: bool,
    pub(super) has_shovel: bool,
    pub(super) hand_empty: bool,
    pub(super) holding: bool,
    area: Option<(Area, Result<(), Problem>)>,
    ask: Option<Area>,
    /// `/claim shovel` was granted: put the shovel into this slot.
    pub(super) give_shovel: Option<u8>,
}

impl Answers {
    /// What the regions plugin says of this area. `None` = not asked yet: change nothing and return, `fetch` asks it and the
    /// caller starts again.
    pub(super) fn area(&mut self, k: &str, dim: &str, a: (i32, i32), b: (i32, i32)) -> Option<Result<(), Problem>> {
        let area = Area { k: k.to_owned(), dim: dim.to_owned(), a, b };
        match &self.area {
            Some((asked, verdict)) if *asked == area => Some(verdict.clone()),
            _ => {
                self.ask = Some(area);
                None
            }
        }
    }

    /// Ask what was missing. `false` = nothing was: the work is done.
    pub(super) async fn fetch(&mut self) -> bool {
        let Some(area) = self.ask.take() else { return false };
        let verdict = regions_allow(&area).await;
        self.area = Some((area, verdict));
        true
    }
}

pub(super) async fn is_admin(sender: &CommandSender) -> bool {
    c::has_perm(sender, &format!("{NS}:admin")).await
}

struct Claims;

impl Plugin for Claims {
    fn new() -> Self {
        Claims
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: NS.into(),
            version: VERSION.into(),
            authors: vec!["MCSV".into()],
            description: "Land claims by MCSV".into(),
            dependencies: vec![],
            permissions: vec![FS_READ_DATA.into(), FS_WRITE_DATA.into()],
        }
    }

    async fn on_load(&self, context: Context) -> Result<(), String> {
        c::init_data_dir(context.get_data_folder());
        for (node, default) in [("claim", PermissionDefault::Allow), ("admin", PermissionDefault::Op(PermissionLevel::Three))] {
            let _ = context.register_permission(&Permission { node: format!("{NS}:{node}"), description: "Claims".into(), default, children: vec![] });
        }
        let mut book: Book = c::load_json("claims.json").unwrap_or_default();
        book.reindex();
        let ledgers: BTreeMap<String, Ledger> = c::load_json("players.json").unwrap_or_default();
        // `send_block_change` takes a block STATE id, not a block id
        let id_of = |name: &str| pumpkin_plugin_api::world::get_block_by_name(name).map_or(0, |b| b.default_state_id);
        c::log_info(&format!("{} claims", book.claims.len()));
        *STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(State {
            cfg: load(),
            book,
            ledgers,
            sessions: HashMap::new(),
            ignoring: HashSet::new(),
            arrows: HashMap::new(),
            dirty: false,
            secs: 0,
            ticks: 0,
            mark_mine: id_of("light_blue_concrete"),
            mark_clan: id_of("blue_concrete"),
            mark_other: id_of("orange_concrete"),
            mark_preview: id_of("yellow_concrete"),
            border_ids: ["light_blue", "blue", "yellow", "orange", "white", "black"]
                .map(|color| (id_of(&format!("{color}_stained_glass")), id_of(&format!("{color}_concrete")), id_of(&format!("{color}_carpet")))),
            border_y_cache: HashMap::new(),
            draw: DrawStats::default(),
            ground_recheck: Vec::new(),
            draw_from: None,
            draw_missing: false,
            draw_cols: Vec::new(),
            ground_kinds: HashMap::new(),
            border_base: id_of("sea_lantern"),
            border_black: id_of("black_concrete"),
            top_y_cache: HashMap::new(),
            clans: HashMap::new(),
            pacificos: Vec::new(),
            vistos: HashMap::new(),
            alertas: Vec::new(),
            alertado: HashMap::new(),
        });
        c::save_json("status.json", &serde_json::json!({ "version": VERSION, "loaded_at": c::now_secs() }));

        commands::register(&context).await;
        events::register(&context);
        // MINEVATES PATCH: every 10 ticks (0.5 s), so a line follows who walks.
        schedule_repeating_task(10, 10, visual::on_tick);
        Ok(())
    }

    /// Other plugins ask before they change the world for a player (furniture, graves):
    /// `{"kind":"may","player":<uuid hex>,"name":<name>,"world":<dimension>,"x","z","need":
    /// "build"|"container"|"access"}` answers `{"ok":true,"allowed":bool,"owner":<name or null>}`.
    /// Nothing is said to the player; the asker does that.
    async fn handle_ipc_message(&self, _sender: String, message: Vec<u8>) -> Result<Vec<u8>, String> {
        let v: serde_json::Value = serde_json::from_slice(&message).map_err(|e| e.to_string())?;
        let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str).unwrap_or_default();
        if text("kind") != "may" {
            return Err(format!("unknown kind {}", text("kind")));
        }
        let need = match text("need") {
            "access" => land::ACCESS,
            "container" => land::CONTAINER,
            _ => land::BUILD,
        };
        let (Some(x), Some(z)) = (v.get("x").and_then(serde_json::Value::as_f64), v.get("z").and_then(serde_json::Value::as_f64)) else { return Err("x and z are missing".into()) };
        let player = text("player").replace('-', "").to_ascii_lowercase();
        let (x, z) = (x.floor() as i32, z.floor() as i32);
        let owner = {
            let guard = try_lock().ok_or("busy")?;
            let st = guard.as_ref().ok_or("not loaded")?;
            st.book.at(text("world"), x, z).filter(|cl| !player.is_empty() && cl.trust.contains_key(land::CLAN)).map(|cl| cl.owner.clone())
        };
        if let Some(owner) = owner {
            refresh_clans(&[player.clone(), owner], ClanFor::Build).await;
        }
        let guard = try_lock().ok_or("busy")?;
        let st = guard.as_ref().ok_or("not loaded")?;
        let answer = match st.book.at(text("world"), x, z).cloned() {
            None => serde_json::json!({ "ok": true, "allowed": true, "owner": null }),
            Some(cl) => {
                let allowed = st.ignoring.contains(&player)
                    || cl.level_of(&player, &text("name").to_lowercase()) >= need
                    || (!player.is_empty() && cl.trust.get(land::CLAN).copied().unwrap_or(0) >= need && same_clan(st, &player, &cl.owner));
                serde_json::json!({ "ok": true, "allowed": allowed, "owner": cl.owner_name })
            }
        };
        serde_json::to_vec(&answer).map_err(|e| e.to_string())
    }

    async fn on_unload(&self, context: Context) -> Result<(), String> {
        let players = context.get_server().get_all_players();
        // MINEVATES PATCH: the server is told when the last save fails
        let mut saved = Ok(());
        if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut()) {
            // MINEVATES PATCH: a reloaded plugin does not know these blocks, they would stay on the screen
            for p in &players {
                if let Some(session) = st.sessions.get_mut(&key(p)) {
                    visual::clear_center_marks(p, session);
                }
            }
            saved = save(st);
        }
        c::remove_file("status.json");
        saved
    }
}

register_plugin!(Claims);
